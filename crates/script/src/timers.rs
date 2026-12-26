use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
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
    pub delay: Duration,
    pub repeat: bool,
}

#[derive(Default)]
pub(crate) struct Timers {
    entries: BTreeMap<u32, TimerEntry>,
    deadlines: BTreeSet<(Instant, u32)>,
}

impl Timers {
    fn insert(&mut self, id: u32, entry: TimerEntry) {
        if let Some(previous) = self.entries.insert(id, entry) {
            self.deadlines.remove(&(previous.due, id));
        }
        let due = self
            .entries
            .get(&id)
            .map_or(Instant::now(), |entry| entry.due);
        self.deadlines.insert((due, id));
    }

    pub(crate) fn remove(&mut self, id: u32) -> Option<TimerEntry> {
        let entry = self.entries.remove(&id)?;
        self.deadlines.remove(&(entry.due, id));
        Some(entry)
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.deadlines.clear();
    }

    pub(crate) fn get(&self, id: u32) -> Option<&TimerEntry> {
        self.entries.get(&id)
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn contains_key(&self, id: u32) -> bool {
        self.entries.contains_key(&id)
    }

    pub(crate) fn next_due(&self) -> Option<Instant> {
        self.deadlines.first().map(|(due, _)| *due)
    }

    pub(crate) fn due(&self, now: Instant) -> Vec<u32> {
        self.deadlines
            .range(..=(now, u32::MAX))
            .map(|(_, id)| *id)
            .collect()
    }

    pub(crate) fn rearm(&mut self, id: u32, due: Instant) {
        let Some(entry) = self.entries.get_mut(&id) else {
            return;
        };
        let previous = entry.due;
        entry.due = due;
        self.deadlines.remove(&(previous, id));
        self.deadlines.insert((due, id));
    }

    #[cfg(test)]
    pub(crate) fn delays(&self) -> Vec<Duration> {
        self.entries.values().map(|entry| entry.delay).collect()
    }
}

pub(crate) type SharedTimers = Rc<RefCell<Timers>>;

pub(crate) fn shared() -> SharedTimers {
    Rc::new(RefCell::new(Timers::default()))
}

pub(crate) fn install(ctx: &Ctx<'_>, timers: SharedTimers) -> JsResult<()> {
    let add_timers = timers.clone();
    ctx.globals().set(
        "__kg_timer_add",
        Func::from(
            move |ctx: Ctx<'_>, id: u32, delay_ms: f64, repeat: bool| -> JsResult<()> {
                let mut timers = add_timers.borrow_mut();
                if !timers.contains_key(id) && timers.len() >= MAX_TIMERS {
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
                let entry = TimerEntry {
                    due: Instant::now() + delay,
                    delay,
                    repeat,
                };
                timers.insert(id, entry);
                Ok(())
            },
        ),
    )?;
    ctx.globals().set(
        "__kg_timer_cancel",
        Func::from(move |id: u32| {
            timers.borrow_mut().remove(id);
        }),
    )?;
    Ok(())
}
