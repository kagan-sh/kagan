use futures::channel::oneshot;
use gpui::BackgroundExecutor;

pub(crate) async fn off_thread<T: Send + 'static>(
    executor: &BackgroundExecutor,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    #[cfg(any(test, feature = "test"))]
    if executor.is_test() {
        executor.allow_parking();
    }
    #[cfg(not(any(test, feature = "test")))]
    let _ = executor;
    let (done, result) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    match result.await {
        Ok(value) => value,
        Err(oneshot::Canceled) => panic!("a blocking worker ended without a result"),
    }
}
