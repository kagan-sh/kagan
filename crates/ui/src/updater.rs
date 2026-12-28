use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task};
use kg_domain::{InstallKind, InstallWhen, OpError, UpdateState, WhatsNew};

pub trait UpdateSource: Send + Sync + 'static {
    fn state(&self) -> UpdateState;
    fn kind(&self) -> InstallKind;
    fn version(&self) -> String;
    fn whats_new(&self) -> Option<WhatsNew>;
    fn whats_new_pending(&self) -> bool;
    fn mark_seen(&self) -> bool;
    fn check(&self) -> Pin<Box<dyn Future<Output = Result<(), OpError>> + Send + 'static>>;
    fn download(
        &self,
        when: InstallWhen,
    ) -> Pin<Box<dyn Future<Output = Result<(), OpError>> + Send + 'static>>;
    fn replace(&self) -> Pin<Box<dyn Future<Output = Result<(), OpError>> + Send + 'static>>;
    fn quit_work(&self) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>>;
    fn subscribe(&self) -> async_channel::Receiver<()>;
}

pub(crate) struct Updater {
    source: Option<Arc<dyn UpdateSource>>,
    state: UpdateState,
    install: InstallKind,
    version: String,
    notes: Option<WhatsNew>,
    seen: Option<String>,
}

struct UpdaterGlobal {
    updater: Entity<Updater>,
    _changes: Option<Task<()>>,
    _quit: Option<Subscription>,
}

impl Global for UpdaterGlobal {}

impl Updater {
    #[must_use]
    pub(crate) fn global(cx: &App) -> Entity<Self> {
        cx.global::<UpdaterGlobal>().updater.clone()
    }

    pub(crate) fn install(cx: &mut App, source: Option<Arc<dyn UpdateSource>>) {
        if cx.has_global::<UpdaterGlobal>() {
            cx.remove_global::<UpdaterGlobal>();
        }
        let version = source.as_ref().map_or_else(
            || env!("CARGO_PKG_VERSION").to_owned(),
            |source| source.version(),
        );
        let changes_source = source.clone();
        let quit_source = source.clone();
        let updater = cx.new(move |_| Updater {
            source,
            state: UpdateState::Unchecked,
            install: InstallKind::Other,
            version,
            notes: None,
            seen: None,
        });
        let changes = changes_source.map(|source| {
            let changes = source.subscribe();
            let weak = updater.downgrade();
            cx.spawn(async move |cx| {
                while changes.recv().await.is_ok() {
                    if weak.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
        });
        let quit = quit_source.map(|source| {
            cx.on_app_quit(move |_| {
                let work = source.quit_work();
                async move {
                    work.await;
                }
            })
        });
        cx.set_global(UpdaterGlobal {
            updater,
            _changes: changes,
            _quit: quit,
        });
    }

    #[must_use]
    pub(crate) fn state(&self) -> UpdateState {
        self.source
            .as_ref()
            .map_or_else(|| self.state.clone(), |source| source.state())
    }

    #[must_use]
    pub(crate) fn kind(&self) -> InstallKind {
        self.source
            .as_ref()
            .map_or(self.install, |source| source.kind())
    }

    #[must_use]
    pub(crate) fn version(&self) -> String {
        self.source
            .as_ref()
            .map_or_else(|| self.version.clone(), |source| source.version())
    }

    #[must_use]
    pub(crate) fn whats_new(&self) -> Option<WhatsNew> {
        self.source
            .as_ref()
            .map_or_else(|| self.notes.clone(), |source| source.whats_new())
    }

    #[must_use]
    pub(crate) fn whats_new_pending(&self) -> bool {
        if let Some(source) = &self.source {
            return source.whats_new_pending();
        }
        self.notes.as_ref().is_some_and(|notes| {
            notes.version == self.version
                && !notes.markdown.trim().is_empty()
                && self.seen.as_deref() != Some(self.version.as_str())
        })
    }

    pub(crate) fn mark_whats_new_seen(&mut self, cx: &mut Context<Self>) {
        if let Some(source) = &self.source {
            if source.mark_seen() {
                cx.notify();
            }
            return;
        }
        if self.seen.as_deref() != Some(self.version.as_str()) {
            self.seen = Some(self.version.clone());
            cx.notify();
        }
    }

    pub(crate) fn check(&mut self, cx: &mut Context<Self>) -> Task<Result<(), OpError>> {
        let Some(source) = self.source.clone() else {
            return Task::ready(Ok(()));
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = source.check().await;
            let _ = this.update(cx, |_, cx| cx.notify());
            result
        })
    }

    pub(crate) fn download(
        &mut self,
        when: InstallWhen,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), OpError>> {
        let Some(source) = self.source.clone() else {
            return Task::ready(Err(OpError::Failed("updates are not available".into())));
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = source.download(when).await;
            let _ = this.update(cx, |_, cx| cx.notify());
            result
        })
    }

    pub(crate) fn replace(&mut self, cx: &mut Context<Self>) -> Task<Result<(), OpError>> {
        let Some(source) = self.source.clone() else {
            return Task::ready(Err(OpError::Failed("updates are not available".into())));
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = source.replace().await;
            let _ = this.update(cx, |_, cx| cx.notify());
            result
        })
    }

    #[cfg(test)]
    pub(crate) fn use_state(
        &mut self,
        state: UpdateState,
        install: InstallKind,
        cx: &mut Context<Self>,
    ) {
        self.state = state;
        self.install = install;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn use_whats_new(
        &mut self,
        markdown: Option<String>,
        seen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.notes = markdown.map(|markdown| WhatsNew {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            markdown,
        });
        self.seen = seen;
        cx.notify();
    }
}

pub fn install_updates(cx: &mut App, source: Arc<dyn UpdateSource>) {
    Updater::install(cx, Some(source));
}
