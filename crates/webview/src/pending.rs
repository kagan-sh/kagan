use std::cell::RefCell;
use std::rc::Rc;

const MAX_PENDING_SCRIPTS: usize = 64;
const MAX_PENDING_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct Eval {
    pub(crate) script: String,
    pub(crate) callback: Option<Box<dyn FnOnce(String) + Send>>,
}

impl Eval {
    pub(crate) fn new(script: &str, callback: Option<Box<dyn FnOnce(String) + Send>>) -> Self {
        Self {
            script: script.to_owned(),
            callback,
        }
    }
}

pub(crate) enum Queued {
    Wait,
    Run(Eval),
    Full,
}

struct PendingState {
    scripts: Vec<Eval>,
    bytes: usize,
}

// A page is not ready until its first navigation commits, so scripts sent before then wait
// together with their callbacks.
#[derive(Clone)]
pub(crate) struct Pending {
    state: Rc<RefCell<Option<PendingState>>>,
}

impl Pending {
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(Some(PendingState {
                scripts: Vec::new(),
                bytes: 0,
            }))),
        }
    }

    pub(crate) fn queue(&self, eval: Eval) -> Queued {
        let mut state = self.state.borrow_mut();
        let Some(pending) = state.as_mut() else {
            return Queued::Run(eval);
        };
        let bytes = pending.bytes.saturating_add(eval.script.len());
        if pending.scripts.len() >= MAX_PENDING_SCRIPTS || bytes > MAX_PENDING_BYTES {
            return Queued::Full;
        }
        pending.bytes = bytes;
        pending.scripts.push(eval);
        Queued::Wait
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn dispatch(&self, eval: Eval, run: impl FnOnce(Eval)) -> Result<(), crate::Error> {
        match self.queue(eval) {
            Queued::Wait => Ok(()),
            Queued::Run(eval) => {
                run(eval);
                Ok(())
            }
            Queued::Full => Err(crate::Error::io(
                "the page is still loading; wait for it and try again",
            )),
        }
    }

    pub(crate) fn take(&self) -> Option<Vec<Eval>> {
        self.state
            .borrow_mut()
            .take()
            .map(|mut pending| std::mem::take(&mut pending.scripts))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if Rc::strong_count(&self.state) > 1 {
            return;
        }
        if let Some(pending) = self.state.borrow_mut().take() {
            for eval in pending.scripts {
                if let Some(callback) = eval.callback {
                    callback(String::new());
                }
            }
        }
    }
}
