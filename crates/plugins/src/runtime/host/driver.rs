pub(crate) struct Driver {
    pub(crate) _cancel: async_channel::Sender<()>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Driver {
    pub(crate) fn new(
        cancel: async_channel::Sender<()>,
        task: tokio::task::JoinHandle<()>,
    ) -> Self {
        Self {
            _cancel: cancel,
            task: Some(task),
        }
    }

    pub(crate) fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.stop();
    }
}
