use std::cell::RefCell;
use std::rc::Rc;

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

// A page is not ready until its first navigation commits, so scripts sent before then wait
// together with their callbacks.
#[derive(Clone)]
pub(crate) struct Pending {
    scripts: Rc<RefCell<Option<Vec<Eval>>>>,
}

impl Pending {
    pub(crate) fn new() -> Self {
        Self {
            scripts: Rc::new(RefCell::new(Some(Vec::new()))),
        }
    }

    pub(crate) fn queue(&self, eval: Eval) -> Result<(), Eval> {
        match self.scripts.borrow_mut().as_mut() {
            Some(scripts) => {
                scripts.push(eval);
                Ok(())
            }
            None => Err(eval),
        }
    }

    pub(crate) fn take(&self) -> Option<Vec<Eval>> {
        self.scripts.borrow_mut().take()
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if Rc::strong_count(&self.scripts) > 1 {
            return;
        }
        if let Some(scripts) = self.scripts.borrow_mut().take() {
            for eval in scripts {
                if let Some(callback) = eval.callback {
                    callback(String::new());
                }
            }
        }
    }
}
