use kg_core::WorkspaceHandle;
use kg_domain::semver::Version;
use serde::{Deserialize, Serialize};

const NOTES_SETTING: &str = "update-notes";
pub(super) const SEEN_SETTING: &str = "update-seen";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CachedNotes {
    pub(super) version: String,
    pub(super) markdown: String,
}

pub(super) async fn saved(workspace: &WorkspaceHandle) -> (Option<CachedNotes>, Option<String>) {
    let notes = workspace
        .host_setting(NOTES_SETTING)
        .await
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value::<CachedNotes>(value).ok());
    let seen = workspace
        .host_setting(SEEN_SETTING)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(str::to_owned));
    (notes, seen)
}

pub(super) async fn cache(
    workspace: &WorkspaceHandle,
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
    if let Err(error) = workspace.set_host_setting(NOTES_SETTING, &value).await {
        kg_core::log::error(format_args!("could not cache update notes: {error}"));
    }
    Some(cached)
}
