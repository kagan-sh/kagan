use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{AutomationId, EnvironmentSpec, Link, OptionChoice, ProjectId, ThreadId, Timestamp};

/// A named text, a program line, and a time, that starts a thread in one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    pub id: AutomationId,
    pub project_id: ProjectId,
    pub name: String,
    pub body: String,
    pub program: String,
    /// Whether each run is a terminal or the agent's own ACP connection.
    #[serde(default)]
    pub link: Link,
    /// The agent's own options to set before its first message, as id and value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionChoice>,
    /// The folder each run starts in.
    pub environment: EnvironmentSpec,
    pub time: AutomationTime,
    pub paused: bool,
    /// When the next run is due. Empty after a one-time automation has started a thread.
    pub next_at: Option<Timestamp>,
    /// Why the last run could not start. Empty once a run starts.
    pub last_error: Option<String>,
    /// The thread each run started, oldest first.
    pub runs: Vec<AutomationRun>,
    /// The last `FAILED_RUNS_LIMIT` runs since the last resume all ended in an error. A due
    /// automation like this pauses instead of starting another run.
    pub failing: bool,
}

/// How a run came to start: its own time, or the person asking for one now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunKind {
    Scheduled,
    Manual,
}

/// One thread an automation started, and how it came to start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRun {
    pub thread_id: ThreadId,
    pub at: Timestamp,
    /// The person pressed Run now, so this run did not move the time.
    pub manual: bool,
}

/// How many runs in a row must end in an error before an automation pauses itself.
pub const FAILED_RUNS_LIMIT: usize = 3;

/// The longest an interval may be, in whole minutes: one day.
pub const INTERVAL_MAX: u16 = 1440;

/// A clock time, as `HH:MM` on the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clock {
    pub hour: u8,
    pub minute: u8,
}

impl FromStr for Clock {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (hour, minute) = text
            .split_once(':')
            .ok_or_else(|| "a clock time is HH:MM, such as 09:00".to_owned())?;
        let (hour, minute): (u8, u8) = (
            hour.trim()
                .parse()
                .map_err(|_| "a clock time is HH:MM, such as 09:00".to_owned())?,
            minute
                .trim()
                .parse()
                .map_err(|_| "a clock time is HH:MM, such as 09:00".to_owned())?,
        );
        if hour > 23 || minute > 59 {
            return Err("a clock time is from 00:00 to 23:59".into());
        }
        Ok(Self { hour, minute })
    }
}

impl fmt::Display for Clock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:02}:{:02}", self.hour, self.minute)
    }
}

/// When an automation starts its next thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum AutomationTime {
    /// Whole minutes between runs, from 1 to 1440.
    Every { minutes: u16 },
    /// Every day at one local clock time.
    Daily { hour: u8, minute: u8 },
    /// Monday to Friday at one local clock time.
    Weekdays { hour: u8, minute: u8 },
    /// A five-field cron expression, in local time.
    Cron { expression: String },
    /// One time, as milliseconds since the Unix epoch.
    Once { at: Timestamp },
}

impl AutomationTime {
    /// Plain words for the time, without a zone: `Every 30 minutes`, `Every day at 09:00`.
    #[must_use]
    pub fn describe(&self) -> String {
        let clock = |hour: u8, minute: u8| format!("{hour:02}:{minute:02}");
        match self {
            Self::Every { minutes } => match minutes {
                60 => "Every hour".into(),
                1440 => "Every day".into(),
                _ => format!("Every {minutes} minutes"),
            },
            Self::Daily { hour, minute } => format!("Every day at {}", clock(*hour, *minute)),
            Self::Weekdays { hour, minute } => {
                format!("Every weekday at {}", clock(*hour, *minute))
            }
            Self::Cron { expression } => format!("Cron {expression}"),
            Self::Once { .. } => "Once".into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeFlags {
    pub every: Option<u16>,
    pub daily: Option<Clock>,
    pub weekdays: Option<Clock>,
    pub cron: Option<String>,
    pub in_minutes: Option<u16>,
}

impl TimeFlags {
    /// How many flags are set.
    #[must_use]
    pub fn count(&self) -> usize {
        usize::from(self.every.is_some())
            + usize::from(self.daily.is_some())
            + usize::from(self.weekdays.is_some())
            + usize::from(self.cron.is_some())
            + usize::from(self.in_minutes.is_some())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum AutomationOp {
    Add {
        name: String,
        body: String,
        project_id: ProjectId,
        program: String,
        #[serde(flatten)]
        time: TimeFlags,
        environment: EnvironmentSpec,
        link: Link,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: Vec<OptionChoice>,
    },
    Update {
        id: AutomationId,
        name: Option<String>,
        text: Option<String>,
        program: Option<String>,
        #[serde(flatten)]
        time: TimeFlags,
        environment: Option<EnvironmentSpec>,
        link: Option<Link>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        options: Option<Vec<OptionChoice>>,
    },
    Run {
        id: AutomationId,
    },
    Pause {
        id: AutomationId,
    },
    Resume {
        id: AutomationId,
    },
    Delete {
        id: AutomationId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    List {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
    Open {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
}
