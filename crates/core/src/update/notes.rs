use gpui::{Context, Task};
use kg_domain::semver::Version;
use serde::{Deserialize, Serialize};

use super::{Updater, WhatsNew};
use crate::host::database::Database;

const NOTES_SETTING: &str = "update-notes";
const SEEN_SETTING: &str = "update-seen";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CachedNotes {
    pub(super) version: String,
    pub(super) markdown: String,
}

pub(super) fn load(database: Database, cx: &mut Context<Updater>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let notes = database
            .call(|store| store.setting(NOTES_SETTING))
            .await
            .ok()
            .flatten()
            .and_then(|value| serde_json::from_value::<CachedNotes>(value).ok());
        let seen = database
            .call(|store| store.setting(SEEN_SETTING))
            .await
            .ok()
            .flatten()
            .and_then(|value| value.as_str().map(str::to_owned));
        _ = this.update(cx, |this, cx| {
            if this.notes.is_none() {
                this.notes = notes;
            }
            if this.seen.is_none() {
                this.seen = seen;
            }
            cx.notify();
        });
    })
}

pub(super) async fn cache(
    database: &Database,
    version: &Version,
    markdown: &str,
) -> Option<CachedNotes> {
    let cached = CachedNotes {
        version: version.to_string(),
        markdown: markdown.to_owned(),
    };
    let Ok(value) = serde_json::to_value(&cached) else {
        return None;
    };
    if let Err(error) = database
        .call(move |store| store.set_setting(NOTES_SETTING, &value))
        .await
    {
        crate::log::error(format_args!("could not cache update notes: {error}"));
    }
    Some(cached)
}

impl Updater {
    /// Returns the signed notes cached for this version.
    #[must_use]
    pub fn whats_new(&self) -> Option<WhatsNew> {
        let cached = self.notes.as_ref()?;
        (cached.version == self.version() && !cached.markdown.trim().is_empty()).then(|| WhatsNew {
            version: cached.version.clone(),
            markdown: cached.markdown.clone(),
        })
    }

    /// Whether cached signed notes for this version wait to be shown once.
    #[must_use]
    pub fn whats_new_pending(&self) -> bool {
        let Some(cached) = self.notes.as_ref() else {
            return false;
        };
        let version = self.version();
        cached.version == version
            && !cached.markdown.trim().is_empty()
            && self.seen.as_deref() != Some(version.as_str())
    }

    /// Marks this version's release notes as seen and remembers that choice.
    pub fn mark_whats_new_seen(&mut self, cx: &mut Context<Self>) {
        let version = self.version();
        if self.seen.as_deref() == Some(version.as_str()) {
            return;
        }
        self.seen = Some(version.clone());
        cx.notify();
        let database = self.database.clone();
        let runtime = self.runtime.clone();
        runtime
            .spawn(async move {
                let value = serde_json::Value::String(version);
                if let Err(error) = database
                    .call(move |store| store.set_setting(SEEN_SETTING, &value))
                    .await
                {
                    crate::log::error(format_args!(
                        "could not save the What's New version: {error}"
                    ));
                }
            })
            .detach();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_whats_new(
        &mut self,
        markdown: Option<String>,
        seen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let version = self.version();
        self.notes = markdown.map(|markdown| CachedNotes { version, markdown });
        self.seen = seen;
        cx.notify();
    }
}
