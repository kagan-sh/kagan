use std::path::PathBuf;

use kg_domain::{ProjectId, ProjectKind};

use super::marks::row_tip;
use crate::kagan::sidebar::state::{Kind, Row};

fn project(kind: ProjectKind) -> Row {
    Row {
        kind: Kind::Project {
            id: ProjectId("personal".into()),
            name: "Personal".into(),
            path: PathBuf::new(),
            open: true,
            kind,
        },
        label: "Personal".into(),
        detail: None,
        selected: false,
        open: true,
    }
}

#[test]
fn the_personal_header_says_what_it_holds() {
    assert_eq!(
        row_tip(&project(ProjectKind::Personal)).as_ref(),
        "Threads that are not in a project. Each one gets its own folder."
    );
    // A standard project keeps its whole name in the tooltip, path and all.
    assert_eq!(
        row_tip(&project(ProjectKind::Standard)).as_ref(),
        "Personal"
    );
}
