use kg_core::WorkspaceHandle;
use kg_domain::UpdateState;

use crate::update::fetch::MANIFEST;
use crate::update::install::Target;
use crate::update::{KEY, Result, TICK, Updater, UpdaterInner, automatic_on, current, saved};

impl Updater {
    pub(crate) fn install(workspace: &WorkspaceHandle) -> Result<Self> {
        let runtime = workspace.runtime()?.clone();
        let workspace = workspace.clone();
        let target = Target::detect();
        let cleaning = target.clone();
        runtime.spawn_blocking(move || cleaning.clean()).detach();
        let (changes, receiver) = async_channel::bounded(1);
        let updater = Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(UpdaterInner {
                version: current(),
                target,
                endpoint: if cfg!(any(test, debug_assertions)) {
                    std::env::var("KG_UPDATE_URL").unwrap_or_else(|_| MANIFEST.into())
                } else {
                    MANIFEST.into()
                },
                key: KEY.into(),
                state: UpdateState::Unchecked,
                asset: None,
                staged: None,
                restart: false,
                checked: None,
                workspace: workspace.clone(),
                runtime: runtime.clone(),
                notes: None,
                seen: None,
                changes,
                automatic: None,
                load: None,
            })),
            changes: receiver,
        };
        let load = {
            let workspace = workspace.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            runtime.spawn(async move {
                let saved = saved(&workspace).await;
                if let Some(inner) = weak.upgrade() {
                    let mut inner = kg_process::lock(&inner);
                    inner.apply_saved(saved);
                    inner.touch();
                }
            })
        };
        let automatic = {
            let workspace = workspace.clone();
            let timer_runtime = runtime.clone();
            let spawn = runtime.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            spawn.spawn(async move {
                loop {
                    let on = automatic_on(&workspace).await;
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    let now = timer_runtime.now();
                    let work = {
                        let mut inner = kg_process::lock(&inner);
                        if on && inner.due(now) {
                            let work = inner.begin_check();
                            inner.touch();
                            work
                        } else {
                            None
                        }
                    };
                    if let Some(work) = work {
                        let outcome = work.await;
                        let mut inner = kg_process::lock(&inner);
                        let _ = inner.finish_check(outcome);
                        inner.touch();
                    }
                    timer_runtime.timer(TICK).await;
                }
            })
        };
        {
            let mut inner = kg_process::lock(&updater.inner);
            inner.load = Some(load);
            inner.automatic = Some(automatic);
        }
        Ok(updater)
    }
}
