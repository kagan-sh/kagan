use std::fmt;
use std::str::FromStr;

use clap::Subcommand;
use serde::{Deserialize, Serialize};

use super::TEXT_MAX;
use super::environment::environment_spec;
use super::thread::parse_choice;
use crate::{
    AutomationId, Cron, EnvironmentSpec, Link, OptionChoice, ProjectId, ThreadId, Timestamp,
};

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
    /// The time one set of CLI flags names, or why the flags do not name exactly one.
    ///
    /// # Errors
    ///
    /// No time flag, more than one, an interval outside 1 to 1440, or a cron expression that does
    /// not parse.
    pub fn from_flags(
        every: Option<u16>,
        daily: Option<Clock>,
        weekdays: Option<Clock>,
        cron: Option<&str>,
        in_minutes: Option<u16>,
        now: Timestamp,
    ) -> Result<Self, String> {
        let chosen = chosen_time_flags(every, daily, weekdays, cron, in_minutes);
        if chosen != 1 {
            return Err(
                "an automation needs a time: --every, --daily, --weekdays, --cron, or --in".into(),
            );
        }
        let interval = |minutes: u16, flag: &str| -> Result<u16, String> {
            if (1..=INTERVAL_MAX).contains(&minutes) {
                Ok(minutes)
            } else {
                Err(format!(
                    "{flag} must be whole minutes from 1 to {INTERVAL_MAX}"
                ))
            }
        };
        if let Some(minutes) = every {
            return Ok(Self::Every {
                minutes: interval(minutes, "--every")?,
            });
        }
        if let Some(clock) = daily {
            return Ok(Self::Daily {
                hour: clock.hour,
                minute: clock.minute,
            });
        }
        if let Some(clock) = weekdays {
            return Ok(Self::Weekdays {
                hour: clock.hour,
                minute: clock.minute,
            });
        }
        if let Some(expression) = cron {
            Cron::parse(expression).map_err(|error| error.to_string())?;
            return Ok(Self::Cron {
                expression: expression.trim().to_owned(),
            });
        }
        let minutes = in_minutes.ok_or("an automation needs a time")?;
        Ok(Self::Once {
            at: Timestamp(
                now.0
                    .saturating_add(i64::from(interval(minutes, "--in")?).saturating_mul(60_000)),
            ),
        })
    }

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum AutomationOp {
    /// Save an automation on a project
    #[command(group(
        clap::ArgGroup::new("time")
            .required(true)
            .multiple(false)
            .args(["every", "daily", "weekdays", "cron", "in_minutes"])
    ))]
    Add {
        name: String,
        /// The text to send once the program is running
        body: String,
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: ProjectId,
        /// The program line, such as `claude` or `codex`
        #[arg(long)]
        program: String,
        /// Whole minutes between runs, from 1 to 1440
        #[arg(long)]
        every: Option<u16>,
        /// Every day at this local clock time, such as 09:00
        #[arg(long)]
        daily: Option<Clock>,
        /// Monday to Friday at this local clock time
        #[arg(long)]
        weekdays: Option<Clock>,
        /// A five-field cron expression, in local time
        #[arg(long)]
        cron: Option<String>,
        /// Run once, this many minutes from now, from 1 to 1440
        #[arg(long = "in")]
        in_minutes: Option<u16>,
        /// The folder each run starts in: project-default, personal, worktree[:<base>[:<branch>]], project-on:checkout:<branch>, or reuse:<environment-id>
        #[arg(long, value_parser = environment_spec, default_value = "project-default")]
        environment: EnvironmentSpec,
        /// What runs the program: a terminal, or a chat program's own ACP connection
        #[arg(long, value_enum, default_value = "terminal")]
        link: Link,
        /// One of the agent's own options to set before its first message, as id=value such as
        /// `model=...`; repeat for each. Needs --link acp
        #[arg(long = "option", value_name = "ID=VALUE", value_parser = parse_choice)]
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: Vec<OptionChoice>,
    },
    /// Change an automation. A field left out keeps its value
    Update {
        id: AutomationId,
        /// The name it gets
        #[arg(long)]
        name: Option<String>,
        /// The text to send once the program is running
        #[arg(long)]
        text: Option<String>,
        /// The program line it runs
        #[arg(long)]
        program: Option<String>,
        /// Whole minutes between runs, from 1 to 1440
        #[arg(long)]
        every: Option<u16>,
        /// Every day at this local clock time, such as 09:00
        #[arg(long)]
        daily: Option<Clock>,
        /// Monday to Friday at this local clock time
        #[arg(long)]
        weekdays: Option<Clock>,
        /// A five-field cron expression, in local time
        #[arg(long)]
        cron: Option<String>,
        /// Run once, this many minutes from now, from 1 to 1440
        #[arg(long = "in")]
        in_minutes: Option<u16>,
        /// The folder each run starts in: project-default, personal, worktree[:<base>[:<branch>]], project-on:checkout:<branch>, or reuse:<environment-id>
        #[arg(long, value_parser = environment_spec)]
        environment: Option<EnvironmentSpec>,
        /// What runs the program: a terminal, or a chat program's own ACP connection
        #[arg(long, value_enum)]
        link: Option<Link>,
        /// Replace the agent options with these, as id=value; repeat for each. No option clears them
        #[arg(long = "option", value_name = "ID=VALUE", value_parser = parse_choice)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        options: Option<Vec<OptionChoice>>,
    },
    /// Start a thread now. The next run does not move
    Run { id: AutomationId },
    /// Pause an automation. A thread it already started keeps running
    Pause { id: AutomationId },
    /// Let a paused automation start threads again
    Resume { id: AutomationId },
    /// Remove an automation. A thread it already started keeps running
    Delete {
        id: AutomationId,
        #[arg(skip)]
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    /// List automations, and the last ten threads their runs started
    List {
        #[arg(long, env = "KG_PROJECT_ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
    /// Show the automations page, opening the window if it is closed, with a new automation for
    /// this project
    Open {
        #[arg(long, env = "KG_PROJECT_ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
}

fn chosen_time_flags(
    every: Option<u16>,
    daily: Option<Clock>,
    weekdays: Option<Clock>,
    cron: Option<&str>,
    in_minutes: Option<u16>,
) -> usize {
    [
        every.is_some(),
        daily.is_some(),
        weekdays.is_some(),
        cron.is_some(),
        in_minutes.is_some(),
    ]
    .into_iter()
    .filter(|chosen| *chosen)
    .count()
}

const NAME_MAX: usize = 120;

pub(super) fn valid(op: &AutomationOp) -> Result<(), String> {
    match op {
        AutomationOp::Add {
            name,
            body,
            program,
            link,
            every,
            daily,
            weekdays,
            cron,
            in_minutes,
            options,
            ..
        } => {
            name_text(name)?;
            text(body)?;
            program_line(program)?;
            link_valid(*link, program, options).map_err(|error| error.to_string())?;
            AutomationTime::from_flags(
                *every,
                *daily,
                *weekdays,
                cron.as_deref(),
                *in_minutes,
                Timestamp(0),
            )?;
            Ok(())
        }
        AutomationOp::Update {
            name,
            text: body,
            program,
            every,
            daily,
            weekdays,
            cron,
            in_minutes,
            ..
        } => {
            if let Some(name) = name {
                name_text(name)?;
            }
            if let Some(body) = body {
                text(body)?;
            }
            if let Some(program) = program {
                program_line(program)?;
            }
            let times = chosen_time_flags(*every, *daily, *weekdays, cron.as_deref(), *in_minutes);
            if times > 1 {
                return Err(
                    "an update takes one time: --every, --daily, --weekdays, --cron, or --in"
                        .into(),
                );
            }
            if times == 1 {
                AutomationTime::from_flags(
                    *every,
                    *daily,
                    *weekdays,
                    cron.as_deref(),
                    *in_minutes,
                    Timestamp(0),
                )?;
            }
            Ok(())
        }
        AutomationOp::Run { .. }
        | AutomationOp::Pause { .. }
        | AutomationOp::Resume { .. }
        | AutomationOp::Delete { .. }
        | AutomationOp::List { .. }
        | AutomationOp::Open { .. } => Ok(()),
    }
}

fn name_text(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("an automation needs a name".into());
    }
    if name.chars().any(crate::unsafe_char) {
        return Err("an automation name cannot hold a control or bidi character".into());
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!("a name is over {NAME_MAX} characters"));
    }
    Ok(())
}

fn text(body: &str) -> Result<(), String> {
    if body.trim().is_empty() {
        return Err("an automation needs text".into());
    }
    if body.len() > TEXT_MAX {
        return Err(format!("text is over {} MiB", TEXT_MAX >> 20));
    }
    Ok(())
}

fn program_line(program: &str) -> Result<(), String> {
    crate::split_program(program.trim())
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("an option is id=value")]
    OptionPair,
    #[error("a chat thread needs an agent that speaks ACP")]
    NeedsAgent,
    #[error("agent options need a chat thread: add --link acp")]
    OptionsNeedChat,
}

/// Whether a link, a program line and its options go together.
///
/// # Errors
///
/// An option is not `id=value`, options are set on a terminal thread, or a chat thread names a
/// program that does not speak ACP.
pub fn link_valid(link: Link, program: &str, options: &[OptionChoice]) -> Result<(), LinkError> {
    for option in options {
        if option.id.trim().is_empty() || option.value.trim().is_empty() {
            return Err(LinkError::OptionPair);
        }
    }
    if link == Link::Acp && crate::chat_command(program.trim()).is_none() {
        return Err(LinkError::NeedsAgent);
    }
    if !options.is_empty() && link == Link::Terminal {
        return Err(LinkError::OptionsNeedChat);
    }
    Ok(())
}
