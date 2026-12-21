use std::rc::Rc;

use gpui::{App, AsyncApp, Task, WeakEntity};
use kg_domain::{BrowserOp, DiffOp, OpError, OpResult, SurfaceOp, ThreadId, UI_UNAVAILABLE, UiOp};

use crate::Workspace;
use crate::host::database::Result;
use crate::workspace::closed;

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

pub(crate) async fn drive(
    this: &WeakEntity<Workspace>,
    job: UiJob,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let driver = this
        .update(cx, |workspace, _| workspace.ui.clone())
        .map_err(closed)?;
    match driver {
        Some(driver) => cx.update(|cx| driver(job, cx)).await,
        None => match job {
            UiJob::Diff(_) => Err(OpError::NotFound("no open window".into())),
            _ => Err(OpError::Failed(UI_UNAVAILABLE.into())),
        },
    }
}
