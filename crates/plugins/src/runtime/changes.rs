use std::sync::{Mutex, OnceLock};

use async_channel::Sender;

fn changes() -> &'static Mutex<Vec<Sender<()>>> {
    static CHANGES: OnceLock<Mutex<Vec<Sender<()>>>> = OnceLock::new();
    CHANGES.get_or_init(|| Mutex::new(Vec::new()))
}

#[must_use]
pub fn subscribe_changes() -> async_channel::Receiver<()> {
    let (sender, receiver) = async_channel::unbounded();
    kg_process::lock(changes()).push(sender);
    receiver
}

pub(crate) fn notify_changed() {
    let mut listeners = kg_process::lock(changes());
    listeners.retain(|listener| listener.try_send(()).is_ok());
}
