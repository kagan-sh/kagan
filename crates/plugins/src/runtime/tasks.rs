use std::future::Future;

use kg_core::RuntimeTask;
use kg_domain::PluginId;

use crate::host::PluginHostHandle;
use crate::module::HostError;
use crate::runtime::context::with_app;
use crate::runtime::error_kind::UNLOADED;

#[cfg(test)]
pub(crate) static REFUSED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn with_live<T>(
    plugin: &PluginId,
    generation: u64,
    work: impl FnOnce() -> T,
) -> Result<T, HostError> {
    with_app(|host| {
        let state = host.read(&());
        if state.is_live(plugin, generation) {
            Ok(work())
        } else {
            #[cfg(test)]
            REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Err(HostError::new(UNLOADED))
        }
    })?
}

pub(crate) fn awaited<T, F>(
    task: F,
    host: &PluginHostHandle,
) -> impl Future<Output = Result<T, HostError>> + Send + 'static + use<T, F>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let host = host.clone();
    async move {
        let (sender, receive) = async_channel::bounded(1);
        host.spawn(async move {
            let _ = sender.send(task.await).await;
        })
        .detach();
        receive.recv().await.map_err(|_| HostError::new(UNLOADED))
    }
}

pub(crate) fn spawn<T, E>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<impl Future<Output = Result<T, E>> + Send, HostError>
where
    T: Send + Unpin + 'static,
    E: Send + Unpin + 'static,
{
    let task: RuntimeTask<Result<T, E>> = with_app(|host| host.spawn_blocking(work))?;
    Ok(task)
}
