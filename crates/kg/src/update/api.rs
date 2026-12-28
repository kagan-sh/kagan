use std::future::Future;
use std::pin::Pin;

use kg_domain::{
    InstallKind, InstallWhen, OpError, OpResult, UpdateOp, UpdateState, UpdateStatus, WhatsNew,
};

use crate::update::Result;
#[cfg(test)]
use crate::update::install::Target;
use crate::update::{DownloadStart, Updater};

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

impl Updater {
    #[must_use]
    pub(crate) fn subscribe(&self) -> async_channel::Receiver<()> {
        self.changes.clone()
    }

    #[must_use]
    pub(crate) fn state(&self) -> UpdateState {
        kg_process::lock(&self.inner).state.clone()
    }

    #[must_use]
    pub(crate) fn kind(&self) -> InstallKind {
        kg_process::lock(&self.inner).target.install
    }

    #[must_use]
    pub(crate) fn version(&self) -> String {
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

    pub(crate) async fn op(&self, op: UpdateOp) -> Result<OpResult> {
        if op == UpdateOp::Check {
            self.check().await?;
        }
        let workspace = kg_process::lock(&self.inner).workspace.clone();
        let automatic = crate::update::automatic_on(&workspace).await;
        Ok(OpResult::Update(self.status(automatic)))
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

    pub(crate) fn download(&self, when: InstallWhen) -> kg_core::RuntimeTask<Result<()>> {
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

    pub(crate) fn replace(&self) -> kg_core::RuntimeTask<Result<()>> {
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

    pub(crate) fn begin_replace(
        &self,
    ) -> Result<kg_core::RuntimeTask<std::result::Result<(), String>>> {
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

    pub(crate) fn quit_work(&self) -> kg_core::RuntimeTask<()> {
        let mut inner = kg_process::lock(&self.inner);
        inner.quit_work()
    }

    #[must_use]
    pub(crate) fn whats_new(&self) -> Option<WhatsNew> {
        kg_process::lock(&self.inner).whats_new()
    }

    #[must_use]
    pub(crate) fn whats_new_pending(&self) -> bool {
        kg_process::lock(&self.inner).whats_new_pending()
    }

    #[must_use]
    pub(crate) fn mark_seen(&self) -> bool {
        let mut inner = kg_process::lock(&self.inner);
        let changed = inner.mark_seen();
        if changed {
            inner.touch();
        }
        changed
    }

    #[cfg(test)]
    pub(super) fn use_source(&self, endpoint: String, key: String, target: Target) {
        let mut inner = kg_process::lock(&self.inner);
        inner.endpoint = endpoint;
        inner.key = key;
        inner.target = target;
    }
}

impl kg_ui::UpdateSource for Updater {
    fn state(&self) -> UpdateState {
        Updater::state(self)
    }

    fn kind(&self) -> InstallKind {
        Updater::kind(self)
    }

    fn version(&self) -> String {
        Updater::version(self)
    }

    fn whats_new(&self) -> Option<WhatsNew> {
        Updater::whats_new(self)
    }

    fn whats_new_pending(&self) -> bool {
        Updater::whats_new_pending(self)
    }

    fn mark_seen(&self) -> bool {
        Updater::mark_seen(self)
    }

    fn check(&self) -> BoxFuture<std::result::Result<(), OpError>> {
        let this = self.clone();
        Box::pin(async move { Updater::check(&this).await })
    }

    fn download(&self, when: InstallWhen) -> BoxFuture<std::result::Result<(), OpError>> {
        let this = self.clone();
        Box::pin(async move { Updater::download(&this, when).await })
    }

    fn replace(&self) -> BoxFuture<std::result::Result<(), OpError>> {
        let this = self.clone();
        Box::pin(async move { Updater::replace(&this).await })
    }

    fn quit_work(&self) -> BoxFuture<()> {
        let this = self.clone();
        Box::pin(async move {
            Updater::quit_work(&this).await;
        })
    }

    fn subscribe(&self) -> async_channel::Receiver<()> {
        Updater::subscribe(self)
    }
}
