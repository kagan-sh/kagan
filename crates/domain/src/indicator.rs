use serde::{Deserialize, Serialize};

use crate::{Thread, ThreadMark, ThreadStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadIndicator {
    Needs,
    Failed,
    Working,
    Ended,
    Unread,
    Idle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadActivity {
    pub busy: bool,
    pub ended: bool,
    pub asked: bool,
}

impl ThreadIndicator {
    #[must_use]
    pub fn of(thread: &Thread, activity: ThreadActivity) -> Self {
        let ThreadActivity { busy, ended, asked } = activity;
        if asked {
            return Self::Needs;
        }
        if thread.status == ThreadStatus::Error {
            return Self::Failed;
        }
        if thread.status == ThreadStatus::Stopping
            || busy && matches!(thread.status, ThreadStatus::Starting | ThreadStatus::Active)
        {
            return Self::Working;
        }
        if ended && thread.status == ThreadStatus::Idle {
            return Self::Ended;
        }
        if thread.unread() || thread.mark == ThreadMark::Done {
            return Self::Unread;
        }
        Self::Idle
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Needs => "needs you",
            Self::Failed => "failed",
            Self::Working => "busy",
            Self::Ended => "ended",
            Self::Unread => "done",
            Self::Idle => "idle",
        }
    }
}
