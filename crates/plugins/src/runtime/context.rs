use std::cell::RefCell;

use crate::host::PluginHostHandle;
use crate::module::HostError;

thread_local! {
    static CURRENT: RefCell<Option<PluginHostHandle>> = const { RefCell::new(None) };
}

pub(crate) fn enter_app<R>(host: &PluginHostHandle, body: impl FnOnce() -> R) -> R {
    struct Reset(Option<PluginHostHandle>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CURRENT.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = CURRENT.with(|slot| slot.borrow_mut().replace(host.clone()));
    let _reset = Reset(previous);
    body()
}

pub(crate) fn with_app<R>(f: impl FnOnce(&PluginHostHandle) -> R) -> Result<R, HostError> {
    let host = CURRENT.with(|slot| slot.borrow().clone());
    host.map(|host| f(&host))
        .ok_or_else(|| HostError::new("no kagan app context"))
}
