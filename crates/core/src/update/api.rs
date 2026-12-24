use kg_domain::{InstallKind, UpdateState, UpdateStatus};

use crate::host::database::Result;
use crate::runtime::RuntimeTask;

#[cfg(any(test, feature = "test"))]
use super::Target;
use super::{DownloadStart, InstallWhen, UpdateChanges, Updater, WhatsNew};

impl Updater {
    #[must_use]
    pub fn changes(&self) -> UpdateChanges {
        UpdateChanges(kg_process::lock(&self.inner).changes.subscribe())
    }

    #[must_use]
    pub fn state(&self) -> UpdateState {
        kg_process::lock(&self.inner).state.clone()
    }

    #[must_use]
    pub fn kind(&self) -> InstallKind {
        kg_process::lock(&self.inner).target.install
    }

    #[must_use]
    pub fn version(&self) -> String {
        kg_process::lock(&self.inner).version.to_string()
    }

    pub(crate) fn status(&self, automatic: bool) -> UpdateStatus {
        let inner = kg_process::lock(&self.inner);
        UpdateStatus {
            version: inner.version.to_string(),
            install: inner.target.install,
            automatic,
            state: inner.state.clone(),
        }
    }

    pub(crate) async fn check(&self) -> Result<()> {
        let work = {
            let mut inner = kg_process::lock(&self.inner);
            let work = inner.begin_check();
            inner.touch();
            work
        };
        let Some(work) = work else {
            return Ok(());
        };
        let outcome = work.await;
        let mut inner = kg_process::lock(&self.inner);
        let result = inner.finish_check(outcome);
        inner.touch();
        result
    }

    pub fn download(&self, when: InstallWhen) -> RuntimeTask<Result<()>> {
        let handle = self.clone();
        let runtime = kg_process::lock(&self.inner).runtime.clone();
        runtime.spawn(async move {
            match handle.begin_download(when) {
                DownloadStart::Changed => Ok(()),
                DownloadStart::Error(error) => Err(error),
                DownloadStart::Started(work) => {
                    let done = work.finish().await;
                    done.apply(&handle)
                }
            }
        })
    }

    pub fn replace(&self) -> RuntimeTask<Result<()>> {
        let handle = self.clone();
        let runtime = kg_process::lock(&self.inner).runtime.clone();
        runtime.spawn(async move {
            let work = handle.begin_replace()?;
            let replaced = work.await;
            handle.finish_replace(replaced)
        })
    }

    pub(crate) fn begin_download(&self, when: InstallWhen) -> DownloadStart {
        let mut inner = kg_process::lock(&self.inner);
        let start = inner.begin_download(when);
        match &start {
            DownloadStart::Started(_) | DownloadStart::Changed => inner.touch(),
            DownloadStart::Error(_) => {}
        }
        start
    }

    pub(crate) fn begin_replace(&self) -> Result<RuntimeTask<std::result::Result<(), String>>> {
        let mut inner = kg_process::lock(&self.inner);
        inner.begin_replace()
    }

    pub(crate) fn finish_replace(&self, replaced: std::result::Result<(), String>) -> Result<()> {
        let mut inner = kg_process::lock(&self.inner);
        let result = inner.finish_replace(replaced);
        if result.is_ok() {
            inner.touch();
        }
        result
    }

    pub fn quit_work(&self) -> RuntimeTask<()> {
        let mut inner = kg_process::lock(&self.inner);
        inner.quit_work()
    }

    #[must_use]
    pub fn whats_new(&self) -> Option<WhatsNew> {
        kg_process::lock(&self.inner).whats_new()
    }

    #[must_use]
    pub fn whats_new_pending(&self) -> bool {
        kg_process::lock(&self.inner).whats_new_pending()
    }

    #[must_use]
    pub fn mark_seen(&self) -> bool {
        let mut inner = kg_process::lock(&self.inner);
        let changed = inner.mark_seen();
        if changed {
            inner.touch();
        }
        changed
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_state(&self, state: UpdateState, target: Target) {
        let mut inner = kg_process::lock(&self.inner);
        inner.set_for_test(state, target);
        inner.touch();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_whats_new(&self, markdown: Option<String>, seen: Option<String>) {
        let mut inner = kg_process::lock(&self.inner);
        inner.set_whats_new(markdown, seen);
        inner.touch();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_source(&self, endpoint: String, key: String, target: Target) {
        let mut inner = kg_process::lock(&self.inner);
        inner.endpoint = endpoint;
        inner.key = key;
        inner.target = target;
    }
}
