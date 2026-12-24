use gpui::{AsyncApp, WeakEntity};
use kg_domain::{OpError, OpResult, UI_UNAVAILABLE};

pub use crate::workspace::ui::{UiDispatch, UiJob};

use crate::host::database::Result;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;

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
        None => Err(OpError::Failed(UI_UNAVAILABLE.into())),
    }
}
