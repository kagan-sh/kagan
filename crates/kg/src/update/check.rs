use kg_core::RuntimeTask;
use kg_domain::{OpError, UpdateState};

use crate::update::Result;
use crate::update::fetch::signed_manifest;
use crate::update::notes;
use crate::update::{CheckOutcome, UpdaterInner, newer, platform};

impl UpdaterInner {
    pub(super) fn begin_check(&mut self) -> Option<RuntimeTask<CheckOutcome>> {
        if matches!(
            self.state,
            UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Ready { .. }
        ) {
            return None;
        }
        self.state = UpdateState::Checking;
        self.checked = Some(self.runtime.now());
        let endpoint = self.endpoint.clone();
        let key = self.key.clone();
        let workspace = self.workspace.clone();
        let current = self.version.clone();
        Some(self.runtime.spawn(async move {
            let found = crate::update::off_thread(move || signed_manifest(&endpoint, &key)).await;
            let manifest = match found {
                Ok(manifest) => manifest,
                Err(error) => return CheckOutcome::Failed(error.to_string()),
            };
            let offered = newer(&current, &manifest.version)
                .zip(manifest.platforms.get(&platform()).cloned());
            let Some((version, asset)) = offered else {
                return CheckOutcome::Current;
            };
            let notes_markdown = manifest
                .notes_markdown
                .as_deref()
                .map(str::trim)
                .filter(|markdown| !markdown.is_empty())
                .map(str::to_owned);
            let cached = match notes_markdown.as_deref() {
                Some(markdown) => notes::cache(&workspace, &version, markdown).await,
                None => None,
            };
            CheckOutcome::Available {
                version,
                asset,
                notes_markdown,
                cached,
            }
        }))
    }

    pub(super) fn finish_check(&mut self, outcome: CheckOutcome) -> Result<()> {
        match outcome {
            CheckOutcome::Available {
                version,
                asset,
                notes_markdown,
                cached,
            } => {
                self.asset = Some(asset);
                if let Some(cached) = cached {
                    self.notes = Some(cached);
                }
                self.state = UpdateState::Available {
                    notes: super::notes(&version),
                    version: version.to_string(),
                    notes_markdown,
                };
                Ok(())
            }
            CheckOutcome::Current => {
                self.state = UpdateState::Current;
                Ok(())
            }
            CheckOutcome::Failed(reason) => {
                self.state = UpdateState::Failed {
                    reason: reason.clone(),
                };
                Err(OpError::Failed(reason))
            }
        }
    }
}
