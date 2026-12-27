use kg_domain::{
    AutomationOp, EnvOp, MODE_CATEGORY, ModeRisk, Op, PluginOp, PluginPreviewOp, PreferenceOp,
    ProgramOp, ProjectOp, SavedPromptOp, Slot, SlotChoice, ThreadOp, UpdateTarget,
};

#[must_use]
pub fn asks_person(op: &Op) -> bool {
    match op {
        Op::Project(op) => match op {
            ProjectOp::Remove { .. } => true,
            ProjectOp::List
            | ProjectOp::Get { .. }
            | ProjectOp::Add { .. }
            | ProjectOp::SetProgram { .. }
            | ProjectOp::Reorder { .. } => false,
        },
        Op::Program(op) => match op {
            ProgramOp::Remove { .. } => true,
            ProgramOp::Discover { .. }
            | ProgramOp::AcpCatalog
            | ProgramOp::List { .. }
            | ProgramOp::Save { .. }
            | ProgramOp::Rename { .. }
            | ProgramOp::Pin { .. } => false,
        },
        Op::Env(op) => match op {
            EnvOp::Set { .. } | EnvOp::Remove { .. } => true,
            EnvOp::List { .. } => false,
        },
        Op::SavedPrompt(op) => match op {
            SavedPromptOp::Delete { .. } => true,
            SavedPromptOp::Add { .. }
            | SavedPromptOp::Edit { .. }
            | SavedPromptOp::Search { .. }
            | SavedPromptOp::Star { .. }
            | SavedPromptOp::Send { .. } => false,
        },
        Op::Thread(op) => thread_asks_person(op),
        Op::Automation(op) => automation_asks_person(op),
        Op::Preference(op) => match op {
            PreferenceOp::Set { key, .. } => Slot::ALL
                .iter()
                .any(|slot| slot.preference() == key.as_str()),
            PreferenceOp::Get { .. } => false,
        },
        Op::Plugin(op) => plugin_asks_person(op),
        Op::Status { .. }
        | Op::Guide { .. }
        | Op::Skill(_)
        | Op::Open
        | Op::Environment(_)
        | Op::Sidebar
        | Op::Section(_)
        | Op::Theme(_)
        | Op::Settings(_)
        | Op::Window(_)
        | Op::Surface(_)
        | Op::Keymap(_)
        | Op::Instructions(_)
        | Op::Ui(_)
        | Op::Notify(_)
        | Op::Browser(_)
        | Op::Diff(_)
        | Op::Preview(_)
        | Op::Diagnostics(_)
        | Op::Update(_)
        | Op::Usage(_) => false,
    }
}

fn thread_asks_person(op: &ThreadOp) -> bool {
    match op {
        ThreadOp::Delete { .. }
        | ThreadOp::DeleteArchived
        | ThreadOp::DeleteArchivedMany { .. }
        | ThreadOp::EditSent { .. } => true,
        ThreadOp::Option { option, value, .. } => {
            option == MODE_CATEGORY && ModeRisk::of(value, value)
        }
        ThreadOp::Run(run) => crate::automation::risky_choices(&run.options),
        ThreadOp::Get { .. }
        | ThreadOp::List { .. }
        | ThreadOp::Stop { .. }
        | ThreadOp::Cancel { .. }
        | ThreadOp::Input { .. }
        | ThreadOp::Resize { .. }
        | ThreadOp::Screen { .. }
        | ThreadOp::Scroll { .. }
        | ThreadOp::Select { .. }
        | ThreadOp::Copy { .. }
        | ThreadOp::Report { .. }
        | ThreadOp::Paste { .. }
        | ThreadOp::Send { .. }
        | ThreadOp::Queue { .. }
        | ThreadOp::Unqueue { .. }
        | ThreadOp::EditQueued { .. }
        | ThreadOp::Steer { .. }
        | ThreadOp::Continue { .. }
        | ThreadOp::Terminal(_)
        | ThreadOp::Turn(_)
        | ThreadOp::Details { .. }
        | ThreadOp::Links { .. }
        | ThreadOp::Archive { .. }
        | ThreadOp::Unarchive { .. }
        | ThreadOp::SetPinned { .. }
        | ThreadOp::Notify { .. }
        | ThreadOp::Rename { .. }
        | ThreadOp::Move { .. }
        | ThreadOp::SetParent { .. }
        | ThreadOp::MarkRead { .. }
        | ThreadOp::Metadata { .. }
        | ThreadOp::SetMetadata { .. }
        | ThreadOp::Events { .. }
        | ThreadOp::WaitEvent { .. }
        | ThreadOp::Wait { .. }
        | ThreadOp::Ask { .. }
        | ThreadOp::Search { .. }
        | ThreadOp::StartAgain { .. }
        | ThreadOp::Wake { .. }
        | ThreadOp::Tools { .. }
        | ThreadOp::Files { .. }
        | ThreadOp::CallTool { .. }
        | ThreadOp::Interactions { .. } => false,
    }
}

fn automation_asks_person(op: &AutomationOp) -> bool {
    match op {
        AutomationOp::Delete { .. } => true,
        AutomationOp::Add { .. } | AutomationOp::Update { .. } => {
            crate::automation::risky_options(op)
        }
        AutomationOp::Run { .. }
        | AutomationOp::Pause { .. }
        | AutomationOp::Resume { .. }
        | AutomationOp::List { .. }
        | AutomationOp::Open { .. } => false,
    }
}

fn plugin_asks_person(op: &PluginOp) -> bool {
    match op {
        PluginOp::Install { .. }
        | PluginOp::Remove { .. }
        | PluginOp::Preview {
            op: PluginPreviewOp::Start { .. },
        }
        | PluginOp::Use {
            id: SlotChoice::Plugin(_),
            ..
        } => true,
        PluginOp::CancelInstall
        | PluginOp::Start
        | PluginOp::Cli { .. }
        | PluginOp::Command { .. }
        | PluginOp::New { .. }
        | PluginOp::Check { .. }
        | PluginOp::Share { .. }
        | PluginOp::Reload { .. }
        | PluginOp::Dev { .. }
        | PluginOp::Preview {
            op: PluginPreviewOp::Stop { .. } | PluginPreviewOp::List,
        }
        | PluginOp::Logs { .. }
        | PluginOp::Types { .. }
        | PluginOp::List
        | PluginOp::Update {
            target: UpdateTarget::One(_) | UpdateTarget::All,
            ..
        }
        | PluginOp::Outdated
        | PluginOp::Index { .. }
        | PluginOp::Search { .. }
        | PluginOp::Enable { .. }
        | PluginOp::Disable { .. }
        | PluginOp::Rail { .. }
        | PluginOp::Config { .. }
        | PluginOp::Use {
            id: SlotChoice::Kagan,
            ..
        } => false,
    }
}
