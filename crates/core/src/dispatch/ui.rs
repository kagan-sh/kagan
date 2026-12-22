use std::rc::Rc;

use gpui::{App, Task};
use kg_domain::{BrowserOp, DiffOp, OpError, OpResult, SurfaceOp, ThreadId, UiOp};

#[derive(Clone, Debug)]
pub enum UiJob {
    Op(UiOp),
    Surface(SurfaceOp),
    Browser(BrowserOp),
    Diff(DiffOp),
    NewTheme {
        id: String,
        from: Option<String>,
    },
    Preview {
        thread: Option<ThreadId>,
        path: String,
    },
}

pub type UiDispatch = Rc<dyn Fn(UiJob, &mut App) -> Task<std::result::Result<OpResult, OpError>>>;
