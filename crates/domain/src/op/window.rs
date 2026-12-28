use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowOp {
    About,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    Minimize,
    Zoom,
    Close,
    NextThread,
    PreviousThread,
    Thread { index: u8 },
    NextThreadNeedingYou,
    PreviousThreadNeedingYou,
    FocusTerminal,
    ToggleReviewWrap,
    ToggleReviewSplit,
    ToggleActivityLog,
    CommandList,
    ShortcutSheet,
    SearchThreads,
    SavedPrompts,
    NextTerminal,
    PreviousTerminal,
    OpenLocalLink,
    FocusNextSection,
    FocusPreviousSection,
}
