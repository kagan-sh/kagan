use tokio::sync::oneshot;

pub(crate) async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        return match handle.spawn_blocking(work).await {
            Ok(value) => value,
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            Err(error) => panic!("a blocking worker ended without a result: {error}"),
        };
    }
    let (done, result) = oneshot::channel();
    let Ok(_) = std::thread::Builder::new()
        .name("kg-blocking".into())
        .spawn(move || {
            let _ = done.send(work());
        })
    else {
        panic!("a blocking worker could not start");
    };
    match result.await {
        Ok(value) => value,
        Err(error) => panic!("a blocking worker ended without a result: {error}"),
    }
}
