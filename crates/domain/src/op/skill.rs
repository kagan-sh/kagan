use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ProjectId;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum SkillOp {
    Open,
    Start,
    List {
        project_id: Option<ProjectId>,
    },
    Show {
        name: String,
        project_id: Option<ProjectId>,
    },
    Files {
        name: String,
        project_id: Option<ProjectId>,
    },
    New {
        name: String,
        project: bool,
        #[serde(default)]
        template: SkillTemplate,
        project_id: Option<ProjectId>,
    },
    Add {
        path: PathBuf,
        project: bool,
        project_id: Option<ProjectId>,
    },
    Update {
        name: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<String>,
        project_id: Option<ProjectId>,
    },
    Remove {
        name: String,
        project_id: Option<ProjectId>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkillTemplate {
    #[default]
    Blank,
    ReviewPr,
    ReleaseNotes,
    DebugTest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub disable_model_invocation: bool,
    #[serde(default)]
    pub hint: Option<String>,
    pub source: SkillSource,
    pub path: Option<PathBuf>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if takes the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillSource {
    Bundled,
    Plugin,
    User,
    Project,
}
