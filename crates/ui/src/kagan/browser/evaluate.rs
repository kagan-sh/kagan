use crate::kagan::browser::agent::session::ENDED;
use crate::kagan::browser::snapshot::UNREADABLE;
use crate::web_page::WebPage;
use gpui::Entity;
use std::time::Duration;

pub(super) async fn evaluate(
    page: &Entity<WebPage>,
    script: &str,
    handle: gpui::AnyWindowHandle,
    wait: Duration,
    cx: &mut gpui::AsyncApp,
) -> Result<String, kg_domain::OpError> {
    let view = cx.update(|cx| page.read(cx).view().clone());
    evaluate_view(&view, script, handle, wait, cx).await
}

// The same wait and reply for any web view: the Browser's page, or a plugin web panel's.
pub(crate) async fn evaluate_view(
    view: &Entity<kg_webview::WebView>,
    script: &str,
    handle: gpui::AnyWindowHandle,
    wait: Duration,
    cx: &mut gpui::AsyncApp,
) -> Result<String, kg_domain::OpError> {
    use gpui::AppContext as _;
    use kg_domain::OpError;
    let (sender, receiver) = async_channel::bounded::<Option<String>>(1);
    let reply = sender.clone();
    cx.update_window(handle, |_, _, cx| {
        crate::web_page::eval_script(view, script, reply, cx).map_err(OpError::Failed)
    })
    .map_err(|_| OpError::NotFound(ENDED.into()))??;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        let _ = sender.try_send(None); // The waiter may have stopped listening; then there is nothing to tell.
    })
    .detach();
    match receiver.recv().await {
        Ok(Some(text)) if !text.trim().is_empty() => Ok(text),
        Ok(Some(_)) | Err(_) => Err(OpError::Failed(UNREADABLE.into())),
        Ok(None) => Err(OpError::Failed(
            "the page did not answer within 10 seconds".into(),
        )),
    }
}
