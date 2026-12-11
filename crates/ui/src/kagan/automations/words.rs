//! The sentence's vocabulary: the kinds, the folders and the words it still needs, so the page,
//! its brackets and the list say one thing.

use kg_domain::{EnvironmentId, EnvironmentSpec};

/// The time kinds a person chooses between, in the sentence's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Every,
    Daily,
    Weekdays,
    Cron,
    Once,
}

impl Kind {
    pub(super) const ALL: [Self; 5] = [
        Self::Every,
        Self::Daily,
        Self::Weekdays,
        Self::Cron,
        Self::Once,
    ];

    /// The menu's word for the kind.
    pub(super) fn menu(self) -> &'static str {
        match self {
            Self::Every => "Every N minutes",
            Self::Daily => "Every day at a time",
            Self::Weekdays => "Every weekday at a time",
            Self::Cron => "Cron expression",
            Self::Once => "Once, in N minutes",
        }
    }

    /// The time in plain words, for a value the draft holds: `Every day at 09:00`.
    pub(super) fn when(self, value: &str) -> String {
        match self {
            Self::Every => format!("Every {value} minutes"),
            Self::Daily => format!("Every day at {value}"),
            Self::Weekdays => format!("Every weekday at {value}"),
            Self::Cron => {
                let (before, text, _) = super::sentence::cron_schedule(value);
                format!("{before} {text}")
            }
            Self::Once => format!("Once in {value} minutes"),
        }
    }

    /// The sentence's words around its value: `Every day at` + `09:00`, `Every` + `30` + `minutes,`.
    pub(super) fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Every => ("Every", "minutes,"),
            Self::Daily => ("Every day at", ""),
            Self::Weekdays => ("Every weekday at", ""),
            Self::Cron => ("Cron", ""),
            Self::Once => ("Once in", "minutes,"),
        }
    }
}

/// The folder a run starts in, as the bracket and its menu read it.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Folder {
    Project,
    Worktree,
    Personal,
    Thread(EnvironmentId),
    /// A stored folder an edit keeps verbatim until the person picks another one.
    Kept(EnvironmentSpec),
}

impl Folder {
    /// The menu's word for the choice.
    pub(super) fn menu(&self) -> &'static str {
        match self {
            Self::Project => "Project folder",
            Self::Worktree => "New worktree",
            Self::Personal => "Personal folder",
            Self::Thread(_) => "This thread's folder",
            Self::Kept(spec) => environment_label(spec),
        }
    }

    /// The sentence's word for where a run starts.
    pub(super) fn words(&self, project: &str) -> String {
        match self {
            Self::Project => project.to_owned(),
            Self::Worktree => "a new worktree".into(),
            Self::Personal => "the personal folder".into(),
            Self::Thread(_) => "this thread's folder".into(),
            Self::Kept(spec) => environment_label(spec).to_owned(),
        }
    }

    pub(super) fn spec(&self) -> EnvironmentSpec {
        match self {
            Self::Project => EnvironmentSpec::ProjectDefault,
            Self::Worktree => EnvironmentSpec::Worktree {
                base_branch: None,
                branch: None,
            },
            Self::Personal => EnvironmentSpec::Personal,
            Self::Thread(id) => EnvironmentSpec::Reuse {
                environment_id: id.clone(),
            },
            Self::Kept(spec) => spec.clone(),
        }
    }

    pub(super) fn from_spec(spec: &EnvironmentSpec) -> Self {
        match spec {
            EnvironmentSpec::ProjectDefault => Self::Project,
            EnvironmentSpec::Personal => Self::Personal,
            EnvironmentSpec::Reuse { environment_id } => Self::Thread(environment_id.clone()),
            EnvironmentSpec::Worktree {
                base_branch: None,
                branch: None,
            } => Self::Worktree,
            other => Self::Kept(other.clone()),
        }
    }
}

/// One plain word for a stored folder, so a spec the page cannot change still reads.
pub(super) fn environment_label(environment: &EnvironmentSpec) -> &'static str {
    match environment {
        EnvironmentSpec::ProjectDefault => "Project folder",
        EnvironmentSpec::Personal => "Personal folder",
        EnvironmentSpec::Reuse { .. } => "An existing folder",
        EnvironmentSpec::Worktree { .. } => "New worktree",
        EnvironmentSpec::ProjectOn { .. } => "Project folder on a branch",
    }
}

/// What the sentence is still missing, said in the sentence's own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Missing {
    Name,
    Text,
    Program,
    Time,
    Options,
}

impl Missing {
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Name => "Name it.",
            Self::Text => "Say what to send.",
            Self::Program => "Pick a program.",
            Self::Time => "Pick a time.",
            Self::Options => "Agent options are id=value, such as model=opus.",
        }
    }
}
