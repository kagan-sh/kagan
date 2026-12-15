use gpui::{AnyWindowHandle, AsyncApp, CompositionSurfaceId};

pub(crate) async fn remove_surface_when_free(
    window: AnyWindowHandle,
    cx: &mut AsyncApp,
    surface: CompositionSurfaceId,
) {
    for _ in 0..30 {
        match window.update(cx, |_, window, _| {
            window
                .enable_window_composition()
                .map_err(|error| error.to_string())?
                .remove_surface(surface)
                .map_err(|error| error.to_string())?;
            window.refresh();
            Ok::<(), String>(())
        }) {
            Ok(Ok(())) => return,
            Ok(Err(error)) => {
                eprintln!("kg: cannot release WebView composition surface: {error}");
                return;
            }
            Err(_) => {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
            }
        }
    }
    eprintln!("kg: cannot release WebView composition surface: the window stayed busy");
}
