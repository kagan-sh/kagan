use std::cell::Cell;

thread_local! {
    static UNITS: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn work(units: usize) {
    UNITS.with(|seen| seen.set(seen.get().saturating_add(units)));
}

pub(crate) fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
    UNITS.with(|seen| seen.set(0));
    let value = f();
    let units = UNITS.with(Cell::get);
    (value, units)
}
