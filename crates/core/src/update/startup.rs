use kg_domain::UpdateState;

use crate::host::database::Database;
use crate::runtime::Runtime;

use super::fetch::MANIFEST;
use super::{KEY, TICK, Target, Updater, UpdaterInner, automatic_on, current, saved};

impl Updater {
    pub(crate) fn install(database: &Database, runtime: &Runtime) -> Self {
        let database = database.clone();
        let runtime = runtime.clone();
        let target = Target::detect();
        let cleaning = target.clone();
        runtime.spawn_blocking(move || cleaning.clean()).detach();
        let (changes, _) = tokio::sync::broadcast::channel(16);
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
                database: database.clone(),
                runtime: runtime.clone(),
                notes: None,
                seen: None,
                changes,
                automatic: None,
                load: None,
            })),
        };
        let load = {
            let database = database.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            runtime.spawn(async move {
                let saved = saved(&database).await;
                if let Some(inner) = weak.upgrade() {
                    let mut inner = kg_process::lock(&inner);
                    inner.apply_saved(saved);
                    inner.touch();
                }
            })
        };
        let automatic = {
            let database = database.clone();
            let timer_runtime = runtime.clone();
            let spawn = runtime.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            spawn.spawn(async move {
                loop {
                    let on = automatic_on(&database).await;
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
        updater
    }
}
