//! Boundary displacement only: the list keeps its clamped logical position.

use crate::base::overscroll::Overscroll;
use crate::base::{OngoingScrollExt as _, ScrollbarHandle};
use gpui::{
    AnyElement, App, Bounds, ContentMask, DispatchPhase, Element, ElementId, EntityId, Global,
    GlobalElementId, Hitbox, HitboxBehavior, HitboxId, InspectorElementId, IntoElement, LayoutId,
    OngoingScroll, Pixels, Point, ScrollDelta, ScrollEvent, TouchPhase, Window, WindowId, point,
    px,
};
#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};
#[cfg(target_family = "wasm")]
use web_time::Instant;

/// Motion tokens for [`ScrollBounce`]: how far a drag stretches the viewport
/// past an edge, and how quickly a released edge returns.
///
/// Base plays the stretch and the return; the feel belongs to the caller.
/// The default is tuned to feel like a `UIScrollView` bounce on iOS and
/// Android, and like an `NSScrollView` bounce elsewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBounceMotion {
    tracking: f32,
    response: Duration,
    max_stretch: Option<f32>,
}

impl Default for ScrollBounceMotion {
    /// Tuned to feel like a `UIScrollView` bounce on touch platforms; these
    /// are not UIKit constants. Elsewhere the input is a trackpad, whose
    /// accelerated deltas run far past a finger's travel, so the default is
    /// fitted to an `NSScrollView` measured on macOS: the stretch follows
    /// about 0.075 of the travel, the return decays at 12.5 per second, and
    /// the edge stops 36 px out. AppKit stretches by the unaccelerated
    /// travel, which GPUI does not report; the limit keeps a hard swipe as
    /// short as Finder's.
    fn default() -> Self {
        if cfg!(any(target_os = "ios", target_os = "android")) {
            Self {
                tracking: 0.55,
                response: Duration::from_millis(524),
                max_stretch: None,
            }
        } else {
            Self {
                tracking: 0.075,
                // 2π / 12.5
                response: Duration::from_micros(502_655),
                max_stretch: Some(36.),
            }
        }
    }
}

impl ScrollBounceMotion {
    /// Fraction of finger travel the stretched edge follows at first.
    ///
    /// The edge follows less and less as it approaches the viewport height,
    /// which it never reaches. Tracking is independent of the return, so
    /// slowing the return does not change how the finger feels.
    ///
    /// # Panics
    ///
    /// Panics when `tracking` is not finite or not positive.
    pub fn with_tracking(mut self, tracking: f32) -> Self {
        assert!(
            tracking.is_finite() && tracking > 0.,
            "scroll bounce tracking must be finite and positive"
        );
        self.tracking = tracking;
        self
    }

    /// Time scale of the return once the finger lifts.
    ///
    /// Read the way [`crate::base::Spring::new`] reads its response: the period one
    /// full oscillation would take without damping, which is the scale the
    /// return is felt at rather than the moment it stops. The return is
    /// critically damped, so it never crosses the edge. A zero response snaps
    /// the edge back on the spot.
    pub fn with_response(mut self, response: Duration) -> Self {
        self.response = response;
        self
    }

    /// The farthest the edge goes past its end, in pixels, whether stretched
    /// or thrown by a fling. The stretch eases into it rather than stopping
    /// at it.
    ///
    /// # Panics
    ///
    /// Panics when `max_stretch` is not finite or not positive.
    pub fn with_max_stretch(mut self, max_stretch: f32) -> Self {
        assert!(
            max_stretch.is_finite() && max_stretch > 0.,
            "scroll bounce max stretch must be finite and positive"
        );
        self.max_stretch = Some(max_stretch);
        self
    }

    /// Fraction of finger travel the stretched edge follows at first.
    pub fn tracking(&self) -> f32 {
        self.tracking
    }

    /// Time scale of the return once the finger lifts.
    pub fn response(&self) -> Duration {
        self.response
    }

    /// The farthest the edge goes past its end, or `None` when only the
    /// viewport height bounds it.
    pub fn max_stretch(&self) -> Option<f32> {
        self.max_stretch
    }

    /// Undamped angular frequency of the return, or `None` when it snaps.
    fn omega(&self) -> Option<f32> {
        let seconds = self.response.as_secs_f32();
        (seconds > 0.).then(|| std::f32::consts::TAU / seconds)
    }
}

/// Adds vertical touch overscroll to an existing scroll viewport.
///
/// The child owns layout, content, and ordinary scrolling; `handle` must be the
/// child's scroll handle. Only unused vertical deltas stretch the viewport.
/// The stable `id` owns gesture and spring state. Change it when replacing the
/// document. Put fixed chrome (scrollbars, toolbars) outside this wrapper.
///
/// Enabled by default where the platform's own scroll views bounce: iOS,
/// Android and macOS. Reduced motion disables displacement. Keyboard and
/// focus remain owned by the child. No colors, padding, or dimensions are
/// imposed.
///
/// A fresh gesture goes to the innermost area that can scroll in its
/// direction. At an edge it can reach an area around it. Once a bouncing
/// area acquires movement, it keeps the gesture through its release and
/// momentum, stretching at its ends instead of handing the remainder away.
/// A disabled `ScrollBounce` still scrolls its child, but does not stretch
/// or retain a gesture at an edge.
pub struct ScrollBounce {
    id: ElementId,
    handle: Rc<dyn ScrollbarHandle>,
    /// The [`ScrollKey`] of a handle that identifies its area.
    key: Option<ScrollKey>,
    child: AnyElement,
    enabled: bool,
    scroll_wheel: bool,
    motion: ScrollBounceMotion,
    on_scroll: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl ScrollBounce {
    pub fn new<H: ScrollbarHandle + Clone>(
        id: impl Into<ElementId>,
        handle: &H,
        child: impl IntoElement,
    ) -> Self {
        let key = (handle as &dyn std::any::Any)
            .downcast_ref::<crate::base::VirtualListScrollHandle>()
            .map(|handle| handle.scroll_key());
        Self {
            id: id.into(),
            handle: Rc::new(handle.clone()),
            key,
            child: child.into_any_element(),
            enabled: Self::enabled_by_default(),
            scroll_wheel: true,
            motion: ScrollBounceMotion::default(),
            on_scroll: None,
        }
    }

    /// Whether scroll areas bounce on this platform unless told otherwise:
    /// on iOS, Android and macOS, whose own scroll views do.
    pub const fn enabled_by_default() -> bool {
        cfg!(any(
            target_os = "ios",
            target_os = "android",
            target_os = "macos"
        ))
    }

    /// Turn the bounce on or off. Defaults to [`Self::enabled_by_default`].
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Own vertical scrolling using the shared input overscroll engine.
    /// Precise pixel input can bounce; ordinary line-wheel input only scrolls
    /// and cancels any existing displacement. Keep fixed chrome outside it.
    ///
    /// On by default. Turned off, the child scrolls itself and only its
    /// unused deltas stretch the edge; that needs input that emits `Ended`
    /// at finger release, before momentum, as touch does.
    pub fn scroll_wheel(mut self, enabled: bool) -> Self {
        self.scroll_wheel = enabled;
        self
    }

    /// Set how far a drag stretches past an edge and how the edge returns.
    pub fn motion(mut self, motion: ScrollBounceMotion) -> Self {
        self.motion = motion;
        self
    }

    /// Observe a logical scroll performed when a reverse drag leaves the stretched
    /// region. Runs after the handle update, with no internal state borrowed.
    /// Ordinary child scrolling continues to use the child's own notifications.
    pub fn on_scroll(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_scroll = Some(Rc::new(handler));
        self
    }
}

#[derive(Default)]
struct State {
    physics: Physics,
    overscroll: Overscroll,
    sampled_at: Option<Instant>,
    ongoing_scroll: OngoingScroll,
    short_drag_distance: Option<f32>,
    last_wheel_at: Option<Instant>,
    /// Sign of the stream being suppressed, when it is known to be momentum
    /// that cannot reverse. `None` suppresses both directions.
    suppressed_direction: Option<f32>,
    wheel_hold: WheelHold,
}

impl State {
    /// A terminal consumed elsewhere still releases this area's acquired drag.
    fn finish_wheel_end(&mut self, extent: f32) -> bool {
        if let Some((phase, at)) = self.wheel_hold.take_end()
            && self.overscroll.is_dragging()
        {
            let changed = self.overscroll.packet(0., phase, extent, at, |_| 0.);
            if !self.overscroll.is_dragging() {
                self.wheel_hold.note_release(at);
            }
            changed
        } else {
            false
        }
    }

    /// Release the edge. A stretch made outside a gesture is momentum (or a
    /// phaseless wheel) hitting the edge; that stream only pushes outward,
    /// so an inward packet is a new scroll and ends the suppression. After a
    /// gesture's own release the suppressed momentum may point either way.
    fn release(&mut self, from_rest: bool) {
        self.physics.release();
        self.suppressed_direction =
            (from_rest && self.physics.suppress_momentum).then(|| self.physics.offset().signum());
    }
}

// GPUI starts a normal touch pan only after its 8 px touch slop, but a touch
// catching a fling starts at zero displacement. A short catch should stop the
// old fling rather than turn a few fast pixels into a new one.
const CATCH_DRAG_SLOP: f32 = 8.;

// Momentum arrives once per frame until it stops, so a longer silence means
// the suppressed stream has ended. Smooth-scrolling mouse drivers on macOS
// send precise deltas with no phase: they never send the `Started` that
// otherwise ends suppression, and would stay locked after one bounce.
const MOMENTUM_GAP: Duration = Duration::from_millis(250);

/// A bouncing area's acquired gesture and its bounded momentum hold.
/// The weak shared signal preserves starts and releases even when another
/// area or an interactive child finishes dispatch before this owner.
#[derive(Default)]
pub(crate) struct WheelHold {
    at: Option<Instant>,
    signal: Rc<WheelSignal>,
}

#[derive(Default)]
struct WheelSignal {
    interrupted: Cell<Option<Instant>>,
    end: Cell<Option<(TouchPhase, Instant)>>,
}

impl WheelHold {
    pub(crate) fn begin(&mut self, event: &ScrollEvent) {
        if event.touch_phase == TouchPhase::Started {
            self.at = None;
        }
    }

    /// Consume retirement before claiming or painting, using its actual time.
    pub(crate) fn take_interruption(&mut self) -> Option<Instant> {
        let at = self.signal.interrupted.take();
        if at.is_some() {
            self.at = None;
        }
        at
    }

    /// A real consumer clears this before applying its original packet.
    /// Otherwise prepaint or the next nonterminal packet finishes the release.
    pub(crate) fn take_end(&mut self) -> Option<(TouchPhase, Instant)> {
        self.signal.end.take()
    }

    pub(crate) fn is_current(&self) -> bool {
        self.at.is_some() && self.signal.interrupted.get().is_none()
    }

    /// A release starts the bounded momentum hold without acquiring again.
    pub(crate) fn note_release(&mut self, now: Instant) {
        if self.is_current() {
            self.at = Some(now);
        }
    }

    /// Movement acquires the gesture; a lift preserves its momentum hold.
    pub(crate) fn hold(
        &mut self,
        bounces: bool,
        moved: bool,
        now: Instant,
        window: &Window,
        view: EntityId,
        cx: &mut App,
    ) {
        self.at = (bounces && (moved || self.at.is_some())).then_some(now);
        let token = Rc::downgrade(&self.signal);
        if self.at.is_none() {
            let owner = cx.default_global::<ScrollOwner>();
            if owner
                .held
                .as_ref()
                .is_some_and(|held| held.token.ptr_eq(&token))
            {
                owner.held = None;
            }
            return;
        }
        self.signal.interrupted.set(None);
        let previous = cx.default_global::<ScrollOwner>().held.replace(HeldScroll {
            token: token.clone(),
            window: window.window_handle().window_id(),
            view,
        });
        if let Some(previous) = previous
            && !previous.token.ptr_eq(&token)
        {
            previous.interrupt(now, cx);
        }
    }

    pub(crate) fn holds(&self, event: &ScrollEvent, now: Instant) -> bool {
        event.touch_phase != TouchPhase::Started
            && self.is_current()
            && self
                .at
                .is_some_and(|at| now.saturating_duration_since(at) < MOMENTUM_GAP)
    }
}

#[derive(Clone)]
struct HeldScroll {
    token: Weak<WheelSignal>,
    window: WindowId,
    view: EntityId,
}

impl HeldScroll {
    fn interrupt(self, now: Instant, cx: &mut App) {
        if let Some(signal) = self.token.upgrade() {
            if signal.interrupted.get().is_none() {
                signal.interrupted.set(Some(now));
            }
            cx.notify(self.view);
        }
    }

    fn note_end(&self, phase: TouchPhase, now: Instant, cx: &mut App) {
        if let Some(signal) = self.token.upgrade() {
            let pending = signal.end.get();
            // A real lift supersedes a queued zero rest packet; a later rest
            // packet must never hide a physical release.
            if pending.is_none()
                || (phase != TouchPhase::Moved
                    && pending.is_some_and(|(phase, _)| phase == TouchPhase::Moved))
            {
                signal.end.set(Some((phase, now)));
                cx.notify(self.view);
            }
        }
    }
}

/// The current dispatch's claim, a physical start not yet acquired by
/// movement, and a weak record of its acquired owner. The start belongs to
/// the active window, not to whichever nested area received its zero packet.
#[derive(Default)]
struct ScrollOwner {
    claim: Option<ScrollClaim>,
    pending_start: Option<WindowId>,
    held: Option<HeldScroll>,
}

#[derive(Clone, Copy)]
struct ScrollClaim {
    hitbox: HitboxId,
    window: WindowId,
    key: Option<ScrollKey>,
    held: bool,
    start: bool,
}

/// Identifies the scroll state an area scrolls, so that an area can tell
/// a [`ScrollBounce`] around it that scrolls the area itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScrollKey(pub(crate) *const ());

impl Global for ScrollOwner {}

/// Observe phases before hit testing, so a release elsewhere in the window
/// also clears an unacquired start. Repeated observations during capture are
/// idempotent. A nonzero terminal carries its start in the selected claim;
/// bubble clears it if no area claimed the packet.
pub(crate) fn observe_scroll(
    event: &ScrollEvent,
    phase: DispatchPhase,
    window: &Window,
    cx: &mut App,
) {
    let id = window.window_handle().window_id();
    let previous = {
        let owner = cx.default_global::<ScrollOwner>();
        if phase.capture()
            && (event.touch_phase == TouchPhase::Started
                || owner.held.as_ref().is_some_and(|held| held.window != id))
        {
            owner.held.take()
        } else {
            None
        }
    };
    if let Some(previous) = previous {
        previous.interrupt(cx.background_executor().now(), cx);
    }
    if phase.capture()
        && (matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled)
            || (event.touch_phase == TouchPhase::Moved
                && event.delta.pixel_delta(px(1.)) == Point::default()))
    {
        // Keep the acquired owner's phase even when the pointer left its
        // viewport or a child consumes the packet. The real consumer still
        // applies its delta once; a skipped owner applies only the zero phase.
        let held = cx.default_global::<ScrollOwner>().held.clone();
        if let Some(held) = held {
            held.note_end(event.touch_phase, cx.background_executor().now(), cx);
        }
    }
    let owner = cx.default_global::<ScrollOwner>();
    if owner.claim.is_some_and(|claim| claim.window != id) {
        owner.claim = None;
    }
    if owner.pending_start.is_some_and(|window| window != id) {
        owner.pending_start = None;
    }
    let terminal = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
    let moved = event.delta.pixel_delta(px(1.)) != Point::default();
    if phase.capture() {
        if event.touch_phase == TouchPhase::Started {
            owner.pending_start = Some(id);
        } else if !moved {
            // GPUI also represents an unmoved trackpad cancellation as
            // Moved(0). It must not turn a later mouse stream into a drag.
            owner.pending_start = None;
        }
    } else if terminal {
        owner.pending_start = None;
    }
}

/// Snapshot a pending start for an Input frame hit outside its text hitbox.
/// Its bubble fallback can run after the unclaimed-terminal cleanup.
pub(crate) fn scroll_start_pending(event: &ScrollEvent, window: &Window, cx: &App) -> bool {
    event.touch_phase != TouchPhase::Started
        && event.delta.pixel_delta(px(1.)) != Point::default()
        && cx.try_global::<ScrollOwner>().is_some_and(|owner| {
            owner.pending_start == Some(window.window_handle().window_id())
                || owner.claim.is_some_and(|claim| {
                    claim.window == window.window_handle().window_id() && claim.start
                })
        })
}

/// Take a physical start only when an area acquires a nonzero packet.
pub(crate) fn take_scroll_start(event: &ScrollEvent, window: &Window, cx: &mut App) -> bool {
    if event.delta.pixel_delta(px(1.)) == Point::default() {
        return false;
    }
    let pending = cx.default_global::<ScrollOwner>().pending_start.take();
    pending == Some(window.window_handle().window_id()) && event.touch_phase != TouchPhase::Started
}

/// Claim in capture, before children paint. An acquired gesture outranks
/// an idle descendant, including on a zero-distance release. A replacement
/// claim inherits the physical start already taken by its ancestor.
pub(crate) fn claim_scroll(
    hitbox: HitboxId,
    key: Option<ScrollKey>,
    held: bool,
    event: &ScrollEvent,
    window: &Window,
    cx: &mut App,
) -> bool {
    let previous = cx.default_global::<ScrollOwner>().claim;
    if previous.is_some_and(|claim| claim.held) && !held {
        return false;
    }
    let start = take_scroll_start(event, window, cx) || previous.is_some_and(|claim| claim.start);
    cx.default_global::<ScrollOwner>().claim = Some(ScrollClaim {
        hitbox,
        window: window.window_handle().window_id(),
        key,
        held,
        start,
    });
    true
}

/// Finish the selected claim before its consumer can stop propagation or
/// return early. A zero start remains pending until movement acquires it.
pub(crate) fn take_scroll(hitbox: HitboxId, event: &ScrollEvent, cx: &mut App) -> Option<bool> {
    let owner = cx.default_global::<ScrollOwner>();
    if !owner.claim.is_some_and(|claim| claim.hitbox == hitbox) {
        return None;
    }
    let claim = owner.claim.take().unwrap();
    if event.delta.pixel_delta(px(1.)) != Point::default()
        || matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled)
    {
        owner.pending_start = None;
    }
    Some(claim.start)
}

fn release_scroll(hitbox: HitboxId, cx: &mut App) {
    let owner = cx.default_global::<ScrollOwner>();
    if owner.claim.is_some_and(|claim| claim.hitbox == hitbox) {
        owner.claim = None;
    }
}

/// Whether a scroll area around `hitbox` claimed this dispatch. Consumers
/// finish their claims; clearing this area's own claim is also defensive
/// against a child that interrupted the previous dispatch.
pub(crate) fn claimed_around(hitbox: HitboxId, window: &Window, cx: &mut App) -> bool {
    release_scroll(hitbox, cx);
    cx.default_global::<ScrollOwner>()
        .claim
        .is_some_and(|claim| claim.hitbox.should_handle_scroll(window))
}

/// Whether the current owner scrolls the state `key` identifies: a
/// [`ScrollBounce`] on an area's own handle scrolls that area, and keeps
/// the wheel.
pub(crate) fn owner_scrolls(key: ScrollKey, cx: &App) -> bool {
    cx.try_global::<ScrollOwner>()
        .is_some_and(|owner| owner.claim.is_some_and(|claim| claim.key == Some(key)))
}

/// `ScrollbarHandle` has no `max_offset`; recover it from the definition
/// `content_size = viewport + max_offset`. Both dispatch phases clamp against
/// this bound and must agree on it.
fn max_scroll_extent(handle: &dyn ScrollbarHandle) -> Pixels {
    (handle.content_size().height - handle.viewport_bounds().size.height).max(px(0.))
}

/// Whether a scroll wheel area at `offset_y`, with `max` to scroll, takes a
/// wheel event moving by `delta`.
///
/// It does while it has room to move that way; at an edge the wheel goes on
/// to a scroll area around it, as nested scroll views do on the web and on
/// macOS. A bouncing area keeps its stretched edge and the rest of a gesture
/// it has taken, so that the gesture bounces at the edge rather than
/// spilling over. It also takes the wheel to stretch an edge when it
/// `may_stretch`: it bounces and no area around it takes the wheel.
fn takes_wheel(
    state: &State,
    event: &ScrollEvent,
    delta: Point<Pixels>,
    offset_y: Pixels,
    max: Pixels,
    may_stretch: bool,
    now: Instant,
) -> bool {
    if max <= px(0.) {
        return false;
    }
    if state.overscroll.offset() != 0.
        || (event.touch_phase != TouchPhase::Started
            && state.wheel_hold.is_current()
            && state.overscroll.is_dragging())
        || state.wheel_hold.holds(event, now)
    {
        return true;
    }
    if delta.x.abs() > delta.y.abs() {
        return false;
    }
    // A packet that moves on neither axis, such as a gesture's start or
    // end, goes to the innermost area that can scroll, which tracks the
    // gesture.
    if delta.y == px(0.) {
        return true;
    }
    let precise = matches!(event.delta, ScrollDelta::Pixels(_));
    (delta.y < px(0.) && offset_y > -max)
        || (delta.y > px(0.) && offset_y < px(0.))
        || (may_stretch && precise)
}

#[doc(hidden)]
pub struct ScrollBouncePrepaintState {
    state: Rc<RefCell<State>>,
    hitbox: Hitbox,
}

impl Element for ScrollBounce {
    type RequestLayoutState = ();
    type PrepaintState = ScrollBouncePrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = window.with_element_state(
            id.expect("ScrollBounce has an id"),
            |state: Option<Rc<RefCell<State>>>, _| {
                let state = state.unwrap_or_default();
                (state.clone(), state)
            },
        );
        let offset = {
            let mut state = state.borrow_mut();
            if !self.enabled || cx.reduce_motion() {
                *state = State::default();
            }
            if self.scroll_wheel {
                let interrupted = state.wheel_hold.take_interruption();
                state.finish_wheel_end(bounds.size.height.as_f32());
                if let Some(at) = interrupted {
                    state.overscroll.interrupt_drag(at);
                }
                state.overscroll.set_motion(self.motion);
                if max_scroll_extent(self.handle.as_ref()) <= px(0.) {
                    state.overscroll.reset();
                }
                if state.overscroll.step(cx.background_executor().now()) {
                    window.request_animation_frame();
                }
                state.overscroll.offset()
            } else {
                state.physics.motion = self.motion;
                let now = Instant::now();
                let elapsed = state
                    .sampled_at
                    .replace(now)
                    .map_or(0., |at| now.duration_since(at).as_secs_f32());
                if state.physics.step(elapsed) {
                    window.request_animation_frame();
                }
                state.physics.offset()
            }
        };
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.with_element_offset(point(px(0.), px(offset)), |window| {
                self.child.prepaint(window, cx);
            });
        });
        // The child's fresh metrics can remove overflow during a drag.
        // Reset against those metrics as well, and repaint any displaced frame.
        if self.scroll_wheel && max_scroll_extent(self.handle.as_ref()) <= px(0.) {
            let mut state = state.borrow_mut();
            let displaced = state.overscroll.offset() != 0.;
            state.overscroll.reset();
            if displaced {
                window.request_animation_frame();
            }
        }
        ScrollBouncePrepaintState { state, hitbox }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.scroll_wheel {
            let state = prepaint.state.clone();
            let hitbox = prepaint.hitbox.id;
            let handle = self.handle.clone();
            let key = self.key;
            let bounces = self.enabled && !cx.reduce_motion();
            let view = window.current_view();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                observe_scroll(event, phase, window, cx);
                if phase != DispatchPhase::Capture {
                    return;
                }
                let released = {
                    let mut state = state.borrow_mut();
                    let interrupted = state.wheel_hold.take_interruption();
                    let terminal =
                        matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
                    let mut changed = false;
                    if !terminal || interrupted.is_some() {
                        changed |= state.finish_wheel_end(bounds.size.height.as_f32());
                    }
                    state.wheel_hold.begin(event);
                    if let Some(at) = interrupted.or_else(|| {
                        (event.touch_phase == TouchPhase::Started)
                            .then(|| cx.background_executor().now())
                    }) {
                        changed |= state.overscroll.interrupt_drag(at);
                    }
                    changed
                };
                if released {
                    cx.notify(view);
                }
                if !hitbox.should_handle_scroll(window) {
                    return;
                }
                let claimed_around = claimed_around(hitbox, window, cx);
                let state = state.borrow();
                let takes = takes_wheel(
                    &state,
                    event,
                    event.delta.pixel_delta(window.line_height()),
                    handle.offset().y,
                    max_scroll_extent(handle.as_ref()),
                    bounces && !claimed_around,
                    cx.background_executor().now(),
                );
                let held = event.touch_phase != TouchPhase::Started
                    && ((state.wheel_hold.is_current() && state.overscroll.is_dragging())
                        || state
                            .wheel_hold
                            .holds(event, cx.background_executor().now()));
                drop(state);
                if takes {
                    claim_scroll(hitbox, key, held, event, window, cx);
                }
            });
        }
        if self.enabled && !self.scroll_wheel && !cx.reduce_motion() {
            let state = prepaint.state.clone();
            let hitbox = prepaint.hitbox.id;
            let handle = self.handle.clone();
            let view = window.current_view();
            let on_scroll = self.on_scroll.clone();
            let mut before = 0.;
            let mut allow_end_bounce = false;
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                let ScrollDelta::Pixels(mut delta) = event.delta else {
                    if phase == DispatchPhase::Capture && hitbox.should_handle_scroll(window) {
                        let mut state = state.borrow_mut();
                        let displaced = state.physics.offset() != 0.;
                        *state = State::default();
                        drop(state);
                        if displaced {
                            cx.notify(view);
                        }
                    }
                    return;
                };
                if !hitbox.should_handle_scroll(window) {
                    return;
                }
                let mut state = state.borrow_mut();
                // Lock the gesture to the axis it started on, so a diagonal
                // swipe cannot wobble out of the stretch from one packet to
                // the next. Both dispatch phases see the same packet, and the
                // lock gives both the same answer.
                state
                    .ongoing_scroll
                    .lock_axis(&mut delta, event.touch_phase);
                if delta.x.abs() > delta.y.abs() {
                    return;
                }
                let ended = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
                let mut scrolled = false;
                let mut changed = false;
                if phase == DispatchPhase::Capture {
                    before = handle.offset().y.as_f32();
                    if event.touch_phase == TouchPhase::Started {
                        state.short_drag_distance = (delta.y == px(0.)).then_some(0.);
                        state.physics.begin(bounds.size.height.as_f32());
                    } else if let Some(distance) = state.short_drag_distance.as_mut() {
                        *distance += delta.y.as_f32().abs();
                        if *distance > CATCH_DRAG_SLOP {
                            state.short_drag_distance = None;
                        }
                    }
                    let suppress_short_drag_momentum = if ended {
                        state.short_drag_distance.take().is_some()
                            && event.touch_phase == TouchPhase::Ended
                    } else {
                        false
                    };
                    // The current Ended packet may still cross an edge; only
                    // momentum packets after it should be suppressed.
                    allow_end_bounce = suppress_short_drag_momentum;
                    let now = cx.background_executor().now();
                    let paused = state
                        .last_wheel_at
                        .replace(now)
                        .is_some_and(|at| now.saturating_duration_since(at) >= MOMENTUM_GAP);
                    let reversed = state.suppressed_direction.is_some_and(|direction| {
                        delta.y != px(0.) && delta.y.as_f32().signum() != direction
                    });
                    if paused || reversed {
                        state.physics.suppress_momentum = false;
                    }
                    if state.physics.suppress_momentum {
                        cx.stop_propagation();
                        return;
                    }
                    if state.physics.offset() != 0. {
                        // Outside a gesture (a phaseless wheel once suppression
                        // lifts) a packet grabs the returning edge and lets it
                        // go again, as it would at rest.
                        let from_rest = !state.physics.dragging;
                        if from_rest {
                            state.physics.begin(bounds.size.height.as_f32());
                        }
                        let remainder = state.physics.pull(delta.y.as_f32());
                        if remainder != 0. {
                            let max = max_scroll_extent(handle.as_ref());
                            let mut offset = handle.offset();
                            offset.y = px(before + remainder).clamp(-max, px(0.));
                            handle.set_offset(offset);
                            scrolled = true;
                        }
                        if ended || from_rest {
                            state.release(from_rest);
                        }
                        changed = true;
                        cx.stop_propagation();
                    } else if ended {
                        state.physics.release();
                    }
                    if suppress_short_drag_momentum {
                        state.physics.suppress_momentum = true;
                        state.suppressed_direction = None;
                    }
                } else {
                    // Div applies deltas immediately but clamps during its next
                    // prepaint. Clamp here so that boundary deltas are not
                    // mistaken for consumed scrolling (ListState clamps eagerly).
                    let mut offset = handle.offset();
                    let max = max_scroll_extent(handle.as_ref());
                    let clamped = offset.y.clamp(-max, px(0.));
                    if clamped != offset.y {
                        offset.y = clamped;
                        handle.set_offset(offset);
                    }
                    let after = offset.y.as_f32();
                    let requested = delta.y.as_f32();
                    // A List can coalesce several packets against one painted
                    // scroll position. Their offset difference alone does not
                    // prove overscroll, especially after direction changes or
                    // a zero-delta Ended packet from a trackpad.
                    let at_outward_edge = (requested > 0. && offset.y == px(0.))
                        || (requested < 0. && offset.y == -max);
                    let residual =
                        (requested - (after - before)).clamp(requested.min(0.), requested.max(0.));
                    if at_outward_edge
                        && residual.abs() > 0.01
                        && (!state.physics.suppress_momentum || allow_end_bounce)
                    {
                        let dragging = state.physics.dragging;
                        if !dragging {
                            state.physics.begin(bounds.size.height.as_f32());
                        }
                        state.physics.pull(residual);
                        if !dragging || ended {
                            state.release(!dragging);
                        }
                        changed = true;
                    }
                }
                if changed {
                    state.sampled_at = Some(Instant::now());
                }
                drop(state);
                if changed {
                    cx.notify(view);
                }
                if scrolled && let Some(handler) = &on_scroll {
                    handler(window, cx);
                }
            });
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx)
        });
        // After the children, so that the areas inside act first.
        if self.scroll_wheel {
            let bounces = self.enabled && !cx.reduce_motion();
            let state = prepaint.state.clone();
            let hitbox = prepaint.hitbox.id;
            let handle = self.handle.clone();
            let view = window.current_view();
            let on_scroll = self.on_scroll.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                    return;
                }
                let Some(start) = take_scroll(hitbox, event, cx) else {
                    return;
                };
                let mut delta = event.delta.pixel_delta(window.line_height());
                let mut state = state.borrow_mut();
                // This selected consumer applies the original phase and delta.
                let _ = state.wheel_hold.take_end();
                if start {
                    state
                        .ongoing_scroll
                        .lock_axis(&mut delta, TouchPhase::Started);
                }
                state
                    .ongoing_scroll
                    .lock_axis(&mut delta, event.touch_phase);
                let max = max_scroll_extent(handle.as_ref());
                if max <= px(0.) {
                    state.overscroll.reset();
                    return;
                }
                // A terminal can drift sideways after the axis lock clears.
                // Its final vertical delta and release still belong here.
                if delta.x.abs() > delta.y.abs()
                    && !matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled)
                {
                    state
                        .overscroll
                        .touch_phase(event.touch_phase, cx.background_executor().now());
                    return;
                }
                let now = cx.background_executor().now();
                let before = handle.offset();
                let precise = matches!(event.delta, ScrollDelta::Pixels(_));
                let changed = if !bounces || !precise {
                    let displaced = state.overscroll.offset() != 0.;
                    state.overscroll.reset();
                    let mut offset = before;
                    offset.y = (before.y + delta.y).clamp(-max, px(0.));
                    handle.set_offset(offset);
                    displaced
                } else if event.touch_phase == TouchPhase::Started
                    && delta.y == px(0.)
                    && state.overscroll.offset() == 0.
                {
                    // Merely observing a touch does not acquire its movement.
                    // The eventual owner receives Started when it takes it.
                    state.overscroll.reset();
                    false
                } else {
                    if start {
                        state.overscroll.packet(
                            0.,
                            TouchPhase::Started,
                            bounds.size.height.as_f32(),
                            now,
                            |_| 0.,
                        );
                    }
                    state.overscroll.packet(
                        delta.y.as_f32(),
                        event.touch_phase,
                        bounds.size.height.as_f32(),
                        now,
                        |dy| {
                            let before = handle.offset();
                            let mut offset = before;
                            let requested = before.y + px(dy);
                            offset.y = requested.clamp(-max, px(0.));
                            handle.set_offset(offset);
                            // Only clamping leaves unused input; subtraction
                            // can leave a rounding residue inside the list.
                            if offset.y == requested {
                                dy
                            } else {
                                (offset.y - before.y).as_f32()
                            }
                        },
                    )
                };
                let acquired = delta.y != px(0.) || state.overscroll.is_dragging();
                state
                    .wheel_hold
                    .hold(bounces && precise, acquired, now, window, view, cx);
                let scrolled = handle.offset() != before;
                drop(state);
                cx.stop_propagation();
                if changed || scrolled {
                    cx.notify(view);
                }
                if scrolled && let Some(handler) = &on_scroll {
                    handler(window, cx);
                }
            });
        }
    }
}

/// The largest outward speed, at most `speed`, that lets an edge at
/// `position` go no farther out than `max`.
///
/// The edge then follows `(position + speed * t) * e^(-ωt)`, which peaks at
/// `speed / ω * e^(ω * position / speed - 1)` when the speed is enough to
/// carry it outward at all.
fn limit_throw(position: f32, speed: f32, omega: f32, max: f32) -> f32 {
    let peak = |speed: f32| {
        if speed <= omega * position {
            position
        } else {
            speed / omega * (omega * position / speed - 1.).exp()
        }
    };
    if peak(speed) <= max {
        return speed;
    }
    let (mut low, mut high) = (0., speed);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if peak(mid) <= max {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

/// The stretch past an edge and its return, shared with the input's own
/// scrolling.
#[derive(Default)]
pub(crate) struct Physics {
    position: f32,
    velocity: f32,
    dragging: bool,
    suppress_momentum: bool,
    extent: f32,
    motion: ScrollBounceMotion,
}

impl Physics {
    pub(crate) fn set_motion(&mut self, motion: ScrollBounceMotion) {
        self.motion = motion;
    }

    pub(crate) fn reset(&mut self) {
        *self = Self {
            motion: self.motion,
            ..Self::default()
        };
    }
    pub(crate) fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Whether a released edge is still on its way.
    pub(crate) fn is_moving(&self) -> bool {
        !self.dragging && (self.position != 0. || self.velocity != 0.)
    }

    pub(crate) fn offset(&self) -> f32 {
        if self.dragging {
            let d = self.extent.max(1.);
            let tracking = self.motion.tracking;
            let stretch = self.position * tracking / (1. + tracking * self.position.abs() / d);
            match self.motion.max_stretch {
                // Follows the stretch closely at first, then eases into the limit.
                Some(max) => max * (stretch / max).tanh(),
                None => stretch,
            }
        } else {
            self.position
        }
    }

    pub(crate) fn begin(&mut self, extent: f32) {
        let offset = self.offset();
        // A displaced edge keeps the extent it was stretched under. The
        // rubber-band curve saturates at the extent, so re-reading a viewport
        // that shrank mid-return (rotation, keyboard) could not place the
        // finger where the edge is: it would snap, then need a long pull back.
        if offset == 0. || self.extent <= 0. {
            self.extent = extent.max(1.);
        }
        // Invert the curves so grabbing a returning edge is continuous.
        let stretch = match self.motion.max_stretch {
            Some(max) => max * (offset / max).clamp(-0.999, 0.999).atanh(),
            None => offset,
        };
        let tracking = self.motion.tracking;
        self.position = stretch / (tracking * (1. - stretch.abs() / self.extent).max(0.01));
        self.velocity = 0.;
        self.dragging = true;
        self.suppress_momentum = false;
    }

    /// Apply finger displacement. Return the part that crosses back into the list.
    pub(crate) fn pull(&mut self, delta: f32) -> f32 {
        let previous = self.position;
        let next = previous + delta;
        if previous != 0. && previous.signum() != next.signum() {
            self.position = 0.;
            next
        } else {
            self.position = next;
            0.
        }
    }

    pub(crate) fn release(&mut self) {
        self.position = self.offset();
        self.dragging = false;
        if self.position != 0. {
            self.suppress_momentum = true;
        }
    }

    /// Let go of the edge the way AppKit does: from wherever it is, it
    /// returns at full speed, and it carries `velocity` outward on the way.
    /// Its path is `(x + velocity * t) * e^(-ωt)`, so an edge at rest is
    /// thrown out and back, and an edge let go while still being pushed
    /// returns a little later. It never crosses the boundary: velocity
    /// pointing back inward is dropped.
    pub(crate) fn let_go(&mut self, velocity: f32) {
        self.position = self.offset();
        self.dragging = false;
        let Some(omega) = self.motion.omega() else {
            self.position = 0.;
            self.velocity = 0.;
            return;
        };
        let mut outward = if self.position * velocity >= 0. {
            velocity
        } else {
            0.
        };
        if let Some(max) = self.motion.max_stretch {
            outward =
                outward.signum() * limit_throw(self.position.abs(), outward.abs(), omega, max);
        }
        self.velocity = outward - omega * self.position;
    }

    /// Exact critically damped spring integration, independent of refresh rate.
    pub(crate) fn step(&mut self, seconds: f32) -> bool {
        if self.dragging || (self.position == 0. && self.velocity == 0.) {
            return false;
        }
        let Some(omega) = self.motion.omega() else {
            self.position = 0.;
            self.velocity = 0.;
            return false;
        };
        let decay = (-omega * seconds).exp();
        let c = self.velocity + omega * self.position;
        self.position = (self.position + c * seconds) * decay;
        self.velocity = (self.velocity - omega * c * seconds) * decay;
        if self.position.abs() < 0.1 && self.velocity.abs() < 1. {
            self.position = 0.;
            self.velocity = 0.;
            false
        } else {
            true
        }
    }
}
