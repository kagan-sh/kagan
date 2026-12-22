use gpui::Context;

use super::Updater;
#[cfg(any(test, feature = "test"))]
use super::notes::CachedNotes;
use super::notes::SEEN_SETTING;

/// Release notes cached from the manifest for a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhatsNew {
    pub version: String,
    pub markdown: String,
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
