pub(crate) struct Driver(tokio::task::JoinHandle<()>);

impl Driver {
    pub(crate) fn new(task: tokio::task::JoinHandle<()>) -> Self {
        Self(task)
    }

    pub(crate) fn stop(&self) {
        self.0.abort();
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.stop();
    }
}
