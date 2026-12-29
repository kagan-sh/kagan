use super::parse::{environment_spec, parse_choice};
use super::value::Link;
use clap::{Args, Subcommand};
use kg_domain::{AutomationId, Clock, EnvironmentSpec, OptionChoice, ProjectId};

/// When an automation runs, as its command names it: one flag to save it, one or none to change it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Args)]
pub struct TimeFlags {
    /// Whole minutes between runs, from 1 to 1440
    #[arg(long)]
    pub every: Option<u16>,
    /// Every day at this local clock time, such as 09:00
    #[arg(long)]
    pub daily: Option<Clock>,
    /// Monday to Friday at this local clock time
    #[arg(long)]
    pub weekdays: Option<Clock>,
    /// A five-field cron expression, in local time
    #[arg(long)]
    pub cron: Option<String>,
    /// Run once, this many minutes from now, from 1 to 1440
    #[arg(long = "in")]
    pub in_minutes: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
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
        #[command(flatten)]
        time: TimeFlags,
        /// The folder each run starts in: project-default, personal, worktree[:<base>[:<branch>]], project-on:checkout:<branch>, or reuse:<environment-id>
        #[arg(long, value_parser = environment_spec, default_value = "project-default")]
        environment: EnvironmentSpec,
        /// What runs the program: a terminal, or a chat program's own ACP connection
        #[arg(long, value_enum, default_value = "terminal")]
        link: Link,
        /// One of the agent's own options to set before its first message, as id=value such as
        /// `model=...`; repeat for each. Needs --link acp
        #[arg(long = "option", value_name = "ID=VALUE", value_parser = parse_choice)]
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
        #[command(flatten)]
        time: TimeFlags,
        /// The folder each run starts in: project-default, personal, worktree[:<base>[:<branch>]], project-on:checkout:<branch>, or reuse:<environment-id>
        #[arg(long, value_parser = environment_spec)]
        environment: Option<EnvironmentSpec>,
        /// What runs the program: a terminal, or a chat program's own ACP connection
        #[arg(long, value_enum)]
        link: Option<Link>,
        /// Replace the agent options with these, as id=value; repeat for each. No option clears them
        #[arg(long = "option", value_name = "ID=VALUE", value_parser = parse_choice)]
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
        confirmed: bool,
    },
    /// List automations, and the last ten threads their runs started
    List {
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// Show the automations page, opening the window if it is closed, with a new automation for
    /// this project
    Open {
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
}

forward_struct! {
    TimeFlags => kg_domain::TimeFlags {
        every,
        daily,
        weekdays,
        cron,
        in_minutes,
    }
}

forward_enum! {
    AutomationOp => kg_domain::AutomationOp {
        Add { name, body, project_id, program, time: into, environment, link: into, options };
        Update { id, name, text, program, time: into, environment, link: map, options };
        Run { id };
        Pause { id };
        Resume { id };
        Delete { id, confirmed };
        List { project_id };
        Open { project_id };
    }
}
