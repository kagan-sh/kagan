use std::pin::pin;
use std::time::Duration;

use async_channel::Sender;
use kg_domain::PluginId;

use crate::ask::{Unanswered, ask};
use crate::host::{PluginHostHandle, WeakHost};
use crate::jobs::{Job, TOOL_TIMEOUT};
use crate::manifest::Schedule;

/// One loop per schedule. Each run waits for the last one to finish, so a run never overlaps
/// the next. Dropping the senders stops the loops.
pub(crate) fn start(
    host: &PluginHostHandle,
    plugin: &PluginId,
    schedules: &[Schedule],
) -> Vec<Sender<()>> {
    let runtime = host.runtime();
    schedules
        .iter()
        .map(|schedule| {
            let plugin = plugin.clone();
            let name = schedule.id.clone();
            let every = Duration::from_mins(u64::from(schedule.every));
            let runtime = runtime.clone();
            let weak = host.weak();
            let (stop, stopped) = async_channel::bounded::<()>(1);
            host.spawn(async move {
                let stopped = stopped.recv();
                let mut stop = pin!(stopped);
                loop {
                    let timer = runtime.timer(every);
                    let timer = pin!(timer);
                    if let futures::future::Either::Left(_) =
                        futures::future::select(stop.as_mut(), timer).await
                    {
                        break;
                    }
                    if tick(&weak, &plugin, &name).await.is_none() {
                        break;
                    }
                }
            })
            .detach();
            stop
        })
        .collect()
}

// `None` once kagan has dropped the host.
async fn tick(host: &WeakHost, plugin: &PluginId, name: &str) -> Option<()> {
    let entity = host.upgrade()?;
    match ask(&entity, plugin, &Job::Schedule { name }, &entity).await {
        Ok(Ok(_)) | Err(Unanswered::Unloaded(_)) => Some(()),
        Ok(Err(message)) => report(host, plugin, &message),
        Err(Unanswered::NotLoaded(error)) => report(host, plugin, &error.to_string()),
        Err(Unanswered::TimedOut(_)) => report(
            host,
            plugin,
            &format!(
                "schedule {name} did not finish within {} seconds",
                TOOL_TIMEOUT.as_secs()
            ),
        ),
    }
}

fn report(host: &WeakHost, plugin: &PluginId, message: &str) -> Option<()> {
    let host = host.upgrade()?;
    let runtime = host.runtime();
    host.update(&mut (), |host, _| {
        host.secrets
            .note_later(plugin, crate::Level::Warn, message, &runtime);
    });
    Some(())
}
