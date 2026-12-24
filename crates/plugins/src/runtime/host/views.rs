use std::sync::Arc;
use std::time::Duration;

use kg_core::RuntimeTask;
use kg_domain::{OpError, PluginId};
use serde_json::Value;

use crate::Result;
use crate::ask::forget_later;
use crate::jobs::{Ended, Job, Jobs, Reply};

use super::{HostCx, MountError, PluginHost, PluginHostHandle};

struct QueuedPage {
    jobs: Arc<Jobs>,
    queued: (String, async_channel::Receiver<Reply>),
    timeout: Duration,
}
impl PluginHost {
    /// Loads the plugin so its script can serve a web panel. The page itself is not a view.
    ///
    /// # Errors
    ///
    /// [`MountError::Failed`] when the runtime refuses the entry.
    pub fn load_plugin(
        &mut self,
        id: &PluginId,
        cx: &mut HostCx,
    ) -> RuntimeTask<std::result::Result<(), MountError>> {
        let load = self.load(id, cx);
        cx.handle().spawn(async move {
            load.await
                .map(|_| ())
                .map_err(|error| MountError::Failed(error.to_string()))
        })
    }

    /// The HTML file panel `panel` shows, when that panel is a web panel.
    #[must_use]
    pub fn web_file(&self, id: &PluginId, panel: &str) -> Option<String> {
        self.panel(id, panel).and_then(|item| item.web.clone())
    }

    fn panel(&self, id: &PluginId, panel: &str) -> Option<&crate::PanelContribution> {
        self.active
            .get(id)?
            .manifest
            .ui
            .panels
            .iter()
            .find(|item| item.id == panel)
    }

    /// Whether the panel keeps cookies and storage. Needs its `store` flag and an approved grant.
    #[must_use]
    pub fn web_store(&self, id: &PluginId, panel: &str) -> bool {
        self.allows_page_store(id) && self.panel(id, panel).is_some_and(|item| item.store)
    }

    /// Whether the approved grant lets this plugin keep page data.
    #[must_use]
    pub fn allows_page_store(&self, id: &PluginId) -> bool {
        self.active
            .get(id)
            .is_some_and(|active| active.grant.page_store)
    }
}
impl PluginHost {
    /// Delivers one JSON page message to the plugin script as a `page` job.
    ///
    /// `alive` is the open page; when it drops, a still-queued job is discarded before `next()`.
    ///
    /// # Errors
    ///
    /// The text is over the size cap, is not JSON, the plugin has no such web panel loaded,
    /// the page is gone, or too many page jobs are already waiting.
    pub fn deliver_page(
        &mut self,
        id: &PluginId,
        panel: &str,
        raw: &str,
        alive: std::sync::Weak<()>,
        cx: &mut HostCx,
    ) -> Result<()> {
        let queued = self.queue_page(id, panel, raw, alive)?;
        forget_later(queued.jobs, queued.queued, queued.timeout, cx);
        Ok(())
    }

    pub fn request_page(
        &mut self,
        id: &PluginId,
        panel: &str,
        raw: &str,
        alive: std::sync::Weak<()>,
        cx: &mut HostCx,
    ) -> RuntimeTask<std::result::Result<Value, String>> {
        let queued = match self.queue_page(id, panel, raw, alive) {
            Ok(queued) => queued,
            Err(error) => return RuntimeTask::ready(Err(error.to_string())),
        };
        let unloaded = format!("plugin {id} was unloaded before it answered {panel}");
        let slow = format!(
            "plugin {id} did not answer {panel} within {} s",
            queued.timeout.as_secs()
        );
        let runtime = cx.runtime();
        cx.handle().spawn(async move {
            let timer = runtime.timer(queued.timeout);
            match queued
                .jobs
                .settled(&queued.queued.0, &queued.queued.1, timer)
                .await
            {
                Ok(reply) => crate::page::checked_reply(reply),
                Err(Ended::Unloaded) => Err(unloaded),
                Err(Ended::TimedOut) => Err(slow),
            }
        })
    }

    fn queue_page(
        &mut self,
        id: &PluginId,
        panel: &str,
        raw: &str,
        alive: std::sync::Weak<()>,
    ) -> Result<QueuedPage> {
        let message = crate::page::parse_message(raw)?;
        if self.web_file(id, panel).is_none() {
            return Err(OpError::Invalid(format!(
                "plugin {id} has no web panel {panel}"
            )));
        }
        if alive.upgrade().is_none() {
            return Err(OpError::Invalid("the web panel is not on screen".into()));
        }
        let jobs = self
            .active
            .get(id)
            .and_then(|active| active.loaded.as_ref())
            .map(|loaded| loaded.jobs.clone())
            .ok_or_else(|| OpError::Invalid(format!("plugin {id} is not loaded")))?;
        let job = Job::Page {
            panel_id: panel,
            message: &message,
        };
        let timeout = job.timeout();
        let Some(queued) = jobs.send_page(&job, alive, raw.len()) else {
            return Err(OpError::Invalid(format!(
                "plugin {id} cannot take another page message"
            )));
        };
        Ok(QueuedPage {
            jobs,
            queued,
            timeout,
        })
    }

    /// Writes a line to the plugin's log: something kagan did with the plugin's request, such as
    /// refusing a key the window already uses.
    pub fn report<C: ?Sized>(&self, plugin: &PluginId, message: &str, _cx: &C) {
        let runtime = PluginHostHandle::try_global(&())
            .as_ref()
            .map_or_else(kg_core::tokio_runtime, PluginHostHandle::runtime);
        self.secrets
            .note_later(plugin, crate::Level::Warn, message, &runtime);
    }

    /// Bytes of page payloads still held for `next()` on this plugin.
    #[must_use]
    pub fn pending_page_bytes(&self, id: &PluginId) -> usize {
        self.active
            .get(id)
            .and_then(|active| active.loaded.as_ref())
            .map_or(0, |loaded| loaded.jobs.pending_page_bytes())
    }
}
impl PluginHost {
    pub fn ensure_loaded(
        &mut self,
        id: &PluginId,
        cx: &mut HostCx,
    ) -> Option<RuntimeTask<std::result::Result<(), String>>> {
        if self
            .active
            .get(id)
            .is_some_and(|active| active.loaded.is_some())
        {
            return None;
        }
        let load = self.load(id, cx);
        Some(
            cx.handle()
                .spawn(async move { load.await.map(|_| ()).map_err(|error| error.to_string()) }),
        )
    }

    #[must_use]
    pub fn is_loading(&self, id: &PluginId) -> bool {
        self.active
            .get(id)
            .and_then(|active| active.loading.as_ref())
            .is_some()
    }

    #[must_use]
    pub fn mount_stale(&self, id: &PluginId, generation: u64, error: Option<&str>) -> bool {
        let failed = error.is_some();
        let Some(active) = self.active.get(id) else {
            return !failed;
        };
        if active.generation != generation {
            return true;
        }
        !failed
            && active.loaded.is_none()
            && active.loading.is_none()
            && !self.warnings.contains_key(id)
    }

    pub fn disable_loaded(&mut self, id: &PluginId, cx: &mut HostCx) {
        self.end_activation(id);
        self.unload(id, cx);
        self.active.remove(id);
        self.warnings.remove(id);
        self.drop_pages(id, &[]);
        cx.notify();
    }
}
