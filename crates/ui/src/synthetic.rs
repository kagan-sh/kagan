use std::cell::Cell;

thread_local! {
    static SYNTHETIC: Cell<u32> = const { Cell::new(0) };
    static PERSON_BLOCKED: Cell<bool> = const { Cell::new(false) };
}

#[must_use]
pub(crate) struct Synthetic;

impl Drop for Synthetic {
    fn drop(&mut self) {
        SYNTHETIC.with(|synthetic| synthetic.set(synthetic.get().saturating_sub(1)));
    }
}

pub(crate) fn synthetic_input() -> Synthetic {
    SYNTHETIC.with(|synthetic| synthetic.set(synthetic.get().saturating_add(1)));
    Synthetic
}

pub(crate) fn is_synthetic() -> bool {
    SYNTHETIC.with(Cell::get) > 0
}

pub(crate) fn mark_person_blocked() {
    PERSON_BLOCKED.with(|blocked| blocked.set(true));
}

pub(crate) fn take_person_blocked() -> bool {
    PERSON_BLOCKED.with(|blocked| {
        let value = blocked.get();
        blocked.set(false);
        value
    })
}
