use kg_domain::semver::Version;
use serde::{Deserialize, Serialize};

use crate::host::database::Database;

const NOTES_SETTING: &str = "update-notes";
pub(super) const SEEN_SETTING: &str = "update-seen";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CachedNotes {
    pub(super) version: String,
    pub(super) markdown: String,
}

pub(super) async fn saved(database: &Database) -> (Option<CachedNotes>, Option<String>) {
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
    (notes, seen)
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
