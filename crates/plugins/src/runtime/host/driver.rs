pub(crate) struct Driver {
    pub(crate) _cancel: async_channel::Sender<()>,
}
