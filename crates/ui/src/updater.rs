use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task};
#[cfg(test)]
use kg_core::Target;
use kg_core::{InstallWhen, Updater as CoreUpdater, WhatsNew};
use kg_domain::{InstallKind, OpError, UpdateState};

pub(crate) struct Updater {
    inner: CoreUpdater,
}

struct UpdaterGlobal {
    updater: Entity<Updater>,
    _changes: Task<()>,
    _quit: Subscription,
}

impl Global for UpdaterGlobal {}

impl Updater {
    #[must_use]
    pub(crate) fn global(cx: &App) -> Entity<Self> {
        cx.global::<UpdaterGlobal>().updater.clone()
    }

    pub(crate) fn install(cx: &mut App, core: CoreUpdater) {
        if cx.has_global::<UpdaterGlobal>() {
            cx.remove_global::<UpdaterGlobal>();
        }
        let mut changes = core.changes();
        let quit_work = core.clone();
        let updater = cx.new(move |_| Updater { inner: core });
        let changes = {
            let weak = updater.downgrade();
            cx.spawn(async move |cx| {
                while changes.changed().await {
                    if weak.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
        };
        let quit = cx.on_app_quit(move |_| {
            let task = quit_work.quit_work();
            async move {
                task.await;
            }
        });
        cx.set_global(UpdaterGlobal {
            updater,
            _changes: changes,
            _quit: quit,
        });
    }

    #[must_use]
    pub(crate) fn state(&self) -> UpdateState {
        self.inner.state()
    }

    #[must_use]
    pub(crate) fn kind(&self) -> InstallKind {
        self.inner.kind()
    }

    #[must_use]
    pub(crate) fn version(&self) -> String {
        self.inner.version()
    }

    #[must_use]
    pub(crate) fn whats_new(&self) -> Option<WhatsNew> {
        self.inner.whats_new()
    }

    #[must_use]
    pub(crate) fn whats_new_pending(&self) -> bool {
        self.inner.whats_new_pending()
    }

    pub(crate) fn mark_whats_new_seen(&mut self, cx: &mut Context<Self>) {
        if self.inner.mark_seen() {
            cx.notify();
        }
    }

    pub(crate) fn download(
        &mut self,
        when: InstallWhen,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), OpError>> {
        cx.notify();
        let inner = self.inner.clone();
        cx.spawn(async move |this, cx| {
            let result = inner.download(when).await;
            let _ = this.update(cx, |_, cx| cx.notify());
            result
        })
    }

    pub(crate) fn replace(&mut self, cx: &mut Context<Self>) -> Task<Result<(), OpError>> {
        cx.notify();
        let inner = self.inner.clone();
        cx.spawn(async move |this, cx| {
            let result = inner.replace().await;
            let _ = this.update(cx, |_, cx| cx.notify());
            result
        })
    }

    #[cfg(test)]
    pub(crate) fn use_state(&mut self, state: UpdateState, target: Target, cx: &mut Context<Self>) {
        self.inner.use_state(state, target);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn use_whats_new(
        &mut self,
        markdown: Option<String>,
        seen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.inner.use_whats_new(markdown, seen);
        cx.notify();
    }
}
