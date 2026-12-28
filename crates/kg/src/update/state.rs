use std::time::Instant;

use kg_domain::WhatsNew;

use crate::update::notes;
use crate::update::{DAY, UpdaterInner};

impl UpdaterInner {
    pub(super) fn due(&self, now: Instant) -> bool {
        self.checked
            .is_none_or(|checked| now.duration_since(checked) >= DAY)
    }

    pub(super) fn whats_new(&self) -> Option<WhatsNew> {
        let cached = self.notes.as_ref()?;
        let version = self.version.to_string();
        (cached.version == version && !cached.markdown.trim().is_empty()).then(|| WhatsNew {
            version: cached.version.clone(),
            markdown: cached.markdown.clone(),
        })
    }

    pub(super) fn whats_new_pending(&self) -> bool {
        let Some(cached) = self.notes.as_ref() else {
            return false;
        };
        let version = self.version.to_string();
        cached.version == version
            && !cached.markdown.trim().is_empty()
            && self.seen.as_deref() != Some(version.as_str())
    }

    pub(super) fn mark_seen(&mut self) -> bool {
        let version = self.version.to_string();
        if self.seen.as_deref() == Some(version.as_str()) {
            return false;
        }
        self.seen = Some(version.clone());
        let workspace = self.workspace.clone();
        let runtime = self.runtime.clone();
        runtime
            .spawn(async move {
                let value = serde_json::Value::String(version);
                if let Err(error) = workspace
                    .set_host_setting(notes::SEEN_SETTING, &value)
                    .await
                {
                    kg_core::log::error(format_args!(
                        "could not save the What's New version: {error}"
                    ));
                }
            })
            .detach();
        true
    }

    pub(super) fn apply_saved(
        &mut self,
        (notes, seen): (Option<notes::CachedNotes>, Option<String>),
    ) {
        if self.notes.is_none() {
            self.notes = notes;
        }
        if self.seen.is_none() {
            self.seen = seen;
        }
    }
}
