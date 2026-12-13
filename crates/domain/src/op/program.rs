use std::path::PathBuf;

use clap::Subcommand;
use serde::{Deserialize, Serialize};

use crate::ProjectId;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ProgramOp {
    #[command(skip)]
    Discover {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
    #[command(skip)]
    AcpCatalog,
    /// Programs found on the PATH, the shell, and the saved programs. The default is the project's program when it is installed, else the first installed known agent
    List {
        #[arg(long = "project")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
    /// Save a program line under a name. A name already saved takes the new line, ACP flag, and icon, and keeps its pin
    Save {
        name: String,
        line: String,
        #[arg(
            long,
            help = "Treat this saved program line as a direct ACP stdio command"
        )]
        #[serde(default)]
        acp: bool,
        #[arg(long, help = "Local SVG icon file (at most 64 KiB)")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<PathBuf>,
    },
    /// Give a saved program another name
    Rename { name: String, to: String },
    /// Delete a saved program after the person approves it in kagan. The project and threads that used its line keep the line
    Remove { name: String },
    /// Pin or unpin a saved program. Pinned ones are listed first among the saved programs
    Pin {
        name: String,
        /// true to pin, false to unpin
        #[arg(action = clap::ArgAction::Set)]
        pinned: bool,
    },
}
