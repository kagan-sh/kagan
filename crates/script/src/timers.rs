use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

use rquickjs::{Ctx, Result as JsResult, function::Func};

const MAX_DELAY_MS: f64 = 86_400_000.0;

pub(crate) struct TimerEntry {
    pub due: Instant,
    pub repeat: Option<Duration>,
}

pub(crate) type SharedTimers = Rc<RefCell<BTreeMap<u32, TimerEntry>>>;

pub(crate) fn shared() -> SharedTimers {
    Rc::new(RefCell::new(BTreeMap::new()))
}

pub(crate) fn install(ctx: &Ctx<'_>, timers: SharedTimers) -> JsResult<()> {
    let add_timers = timers.clone();
    ctx.globals().set(
        "__kg_timer_add",
        Func::from(move |id: u32, delay_ms: f64, repeat: bool| {
            let delay = if delay_ms.is_finite() {
                delay_ms.clamp(0.0, MAX_DELAY_MS)
            } else {
                0.0
            };
            let delay = Duration::from_secs_f64(delay / 1000.0);
            let entry = if repeat {
                TimerEntry {
                    due: Instant::now() + delay,
                    repeat: Some(delay),
                }
            } else {
                TimerEntry {
                    due: Instant::now() + delay,
                    repeat: None,
                }
            };
            add_timers.borrow_mut().insert(id, entry);
        }),
    )?;
    ctx.globals().set(
        "__kg_timer_cancel",
        Func::from(move |id: u32| {
            timers.borrow_mut().remove(&id);
        }),
    )?;
    Ok(())
}
