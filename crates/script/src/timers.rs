use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

use rquickjs::{Ctx, Exception, Result as JsResult, function::Func};

const MAX_DELAY_MS: f64 = 86_400_000.0;
pub(crate) const MAX_TIMERS: usize = 10_000;
pub(crate) const TIMEOUT_FLOOR_MS: f64 = 4.0;
pub(crate) const INTERVAL_FLOOR_MS: f64 = 10.0;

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
        Func::from(
            move |ctx: Ctx<'_>, id: u32, delay_ms: f64, repeat: bool| -> JsResult<()> {
                let mut entries = add_timers.borrow_mut();
                if !entries.contains_key(&id) && entries.len() >= MAX_TIMERS {
                    return Err(Exception::throw_range(
                        &ctx,
                        &format!("a plugin may have at most {MAX_TIMERS} pending timers"),
                    ));
                }
                let floor = if repeat {
                    INTERVAL_FLOOR_MS
                } else {
                    TIMEOUT_FLOOR_MS
                };
                let delay = if delay_ms.is_finite() {
                    delay_ms.clamp(0.0, MAX_DELAY_MS).max(floor)
                } else {
                    floor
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
                entries.insert(id, entry);
                Ok(())
            },
        ),
    )?;
    ctx.globals().set(
        "__kg_timer_cancel",
        Func::from(move |id: u32| {
            timers.borrow_mut().remove(&id);
        }),
    )?;
    Ok(())
}
