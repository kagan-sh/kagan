use std::pin::pin;
use std::time::Duration;

use async_channel::Sender;
use gpui::{AsyncApp, Context, WeakEntity};
use kg_domain::PluginId;

use crate::PluginHost;
use crate::ask::{Unanswered, ask};
use crate::jobs::{Job, TOOL_TIMEOUT};
use crate::manifest::Schedule;
use crate::runtime::app_runtime;

/// One loop per schedule. Each run waits for the last one to finish, so a run never overlaps
/// the next. Dropping the senders stops the loops.
pub(crate) fn start(
    plugin: &PluginId,
    schedules: &[Schedule],
    cx: &mut Context<PluginHost>,
) -> Vec<Sender<()>> {
    let runtime = app_runtime(cx);
    schedules
        .iter()
        .map(|schedule| {
            let plugin = plugin.clone();
            let name = schedule.id.clone();
            let every = Duration::from_mins(u64::from(schedule.every));
            let runtime = runtime.clone();
            let (stop, stopped) = async_channel::bounded::<()>(1);
            cx.spawn(async move |host, cx| {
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
                    if tick(&host, &plugin, &name, cx).await.is_none() {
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
async fn tick(
    host: &WeakEntity<PluginHost>,
    plugin: &PluginId,
    name: &str,
    cx: &mut AsyncApp,
) -> Option<()> {
    let entity = host.upgrade()?;
    match ask(&entity, plugin, &Job::Schedule { name }, cx).await {
        Ok(Ok(_)) | Err(Unanswered::Unloaded(_)) => Some(()),
        Ok(Err(message)) => report(host, plugin, &message, cx),
        Err(Unanswered::NotLoaded(error)) => report(host, plugin, &error.to_string(), cx),
        Err(Unanswered::TimedOut(_)) => report(
            host,
            plugin,
            &format!(
                "schedule {name} did not finish within {} seconds",
                TOOL_TIMEOUT.as_secs()
            ),
            cx,
        ),
    }
}

fn report(
    host: &WeakEntity<PluginHost>,
    plugin: &PluginId,
    message: &str,
    cx: &mut AsyncApp,
) -> Option<()> {
    let runtime = crate::runtime::async_runtime(cx);
    host.update(cx, |host, _| {
        host.secrets
            .note_later(plugin, crate::Level::Warn, message, &runtime);
    })
    .ok()
}
