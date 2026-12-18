use futures::channel::oneshot;

pub(crate) async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    match result.await {
        Ok(value) => value,
        Err(oneshot::Canceled) => panic!("a blocking worker ended without a result"),
    }
}
