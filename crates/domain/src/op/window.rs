use clap::Subcommand;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case")]
pub enum WindowOp {
    /// Show the application name and version
    About,
    /// Hide kagan
    Hide,
    /// Hide the other applications
    HideOthers,
    /// Show the applications hidden by Hide Others
    ShowAll,
    /// Quit. Programs still running end
    Quit,
    /// Minimize the window
    Minimize,
    /// Zoom the window
    Zoom,
    /// Close the window. Programs keep running
    Close,
    /// Open the next visible thread and focus its terminal
    NextThread,
    /// Open the previous visible thread and focus its terminal
    PreviousThread,
    /// Open the Nth visible thread and focus its terminal
    Thread {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=9))]
        index: u8,
    },
    /// Open the next thread needing you and focus its terminal
    NextThreadNeedingYou,
    /// Open the previous thread needing you and focus its terminal
    PreviousThreadNeedingYou,
    /// Focus the shown thread's terminal
    FocusTerminal,
    /// Toggle wrapping in the open diff review
    ToggleReviewWrap,
    /// Toggle side by side in the open diff review
    ToggleReviewSplit,
    /// Show or hide the activity log at the bottom of the window
    ToggleActivityLog,
    /// Open the command list
    CommandList,
    /// Show every shortcut with its key, read-only
    ShortcutSheet,
    /// Open the command list on thread search
    SearchThreads,
    /// Open the command list on saved prompts
    SavedPrompts,
    /// Move the keyboard to the shown thread's next terminal
    NextTerminal,
    /// Move the keyboard to the shown thread's previous terminal
    PreviousTerminal,
    /// Open the newest local link the shown thread printed, such as `localhost:3000`, in the system browser
    OpenLocalLink,
    /// Move the keyboard to the next section: the sidebar, the center, then the right panels
    FocusNextSection,
    /// Move the keyboard to the previous section
    FocusPreviousSection,
}
