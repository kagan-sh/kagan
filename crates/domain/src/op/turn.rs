use clap::Subcommand;
use serde::{Deserialize, Serialize};

use crate::ThreadId;

/// A turn boundary that an agent's hook reports. `start` runs when the person sends a prompt; `end`
/// runs when the agent finishes its reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum TurnOp {
    /// The person sent a prompt
    Start {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// The agent finished its reply
    End {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
}
