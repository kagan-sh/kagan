use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuideChapter {
    Threads,
    Projects,
    Environments,
    Plugins,
    Skills,
    Ui,
    Customize,
    Json,
}
