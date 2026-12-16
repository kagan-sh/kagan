use gpui_kit::AppContext as _;

use kg_domain::{OpError, OpResult, SurfaceOp};

use super::drive;
use crate::kagan::browser::{act, snapshot};

const NEEDS_WINDOW: &str = "web panel control needs a kagan window";

// `kg surface` and `kg ui` driving a panel's page through the same fixed scripts.
pub(crate) async fn run(op: SurfaceOp, cx: &mut gpui_kit::AsyncApp) -> Result<OpResult, OpError> {
    let Some(act) = op.act() else {
        return Err(OpError::Invalid(
            "this surface verb does not drive a page".into(),
        ));
    };
    let Some(handle) = cx.update(|cx| crate::kagan::front(cx).map(|(handle, _)| handle)) else {
        return Err(OpError::Failed(NEEDS_WINDOW.into()));
    };
    // A preview's window is never shown, so a plugin reload that drops the page is not drawn
    // again by itself. Drawing first puts the panel's body back before the page is found.
    cx.update_window(handle, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .map_err(|_| OpError::NotFound(NEEDS_WINDOW.into()))?;
    let Some(action) = act.action else {
        let text = drive::snapshot(act.plugin, act.id, snapshot::SNAPSHOT, handle, cx).await?;
        return Ok(OpResult::SurfaceSnapshot(snapshot::parse_snapshot(&text)?));
    };
    let script = act::script(&action).map_err(OpError::Invalid)?;
    let text = drive::action(act.plugin, act.id, &script, handle, cx).await?;
    snapshot::parse_info(&text)?; // Checks the answer's shape; its value is not used.
    Ok(OpResult::Done)
}
