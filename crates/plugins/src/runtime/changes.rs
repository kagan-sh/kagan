use std::sync::{Mutex, OnceLock};

use async_channel::Sender;

fn changes() -> &'static Mutex<Vec<Sender<()>>> {
    static CHANGES: OnceLock<Mutex<Vec<Sender<()>>>> = OnceLock::new();
    CHANGES.get_or_init(|| Mutex::new(Vec::new()))
}

fn strip_changes() -> &'static Mutex<Vec<Sender<()>>> {
    static CHANGES: OnceLock<Mutex<Vec<Sender<()>>>> = OnceLock::new();
    CHANGES.get_or_init(|| Mutex::new(Vec::new()))
}

fn subscribe(listeners: &Mutex<Vec<Sender<()>>>) -> async_channel::Receiver<()> {
    let (sender, receiver) = async_channel::unbounded();
    kg_process::lock(listeners).push(sender);
    receiver
}

#[must_use]
pub fn subscribe_changes() -> async_channel::Receiver<()> {
    subscribe(changes())
}

#[must_use]
pub fn subscribe_strip_changes() -> async_channel::Receiver<()> {
    subscribe(strip_changes())
}

fn notify(listeners: &Mutex<Vec<Sender<()>>>) {
    let mut listeners = kg_process::lock(listeners);
    listeners.retain(|listener| listener.try_send(()).is_ok());
}

pub(crate) fn notify_changed() {
    notify(changes());
}

pub(crate) fn notify_strip_changed() {
    notify(strip_changes());
}
