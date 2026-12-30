use gpui::actions;

pub(crate) const CONTEXT: &str = "Kagan";

actions!(
    kagan,
    [
        NewThread,
        StopThread,
        CancelTurn,
        SendChat,
        FindInChat,
        NextChatMatch,
        PrevChatMatch,
        NextPrompt,
        PrevPrompt,
        EditMessage,
        ContinueInNewThread,
        ArchiveThread,
        TogglePinned,
        StartAgain,
        SaveDiagnostics,
        CopyThreadId,
        AddProject,
        FocusSidebar,
        FocusNextSection,
        FocusPreviousSection,
        RestoreThread,
        ToggleSidebar,
        ToggleRightSidebar,
        ToggleActivityLog,
        CloseActivityLog,
        DismissRightOverlay,
        DismissLeftOverlay,
        OpenSettings,
        OpenSkills,
        OpenAutomations,
        UseProjectFolder,
        UseWorktreeFolder,
        UseTerminalLink,
        UseChatLink,
        RetryBranches,
        RetryPrograms,
        ToggleStartFold,
        StartNextField,
        StartPreviousField,
        SelectCard,
        ToggleCustomCommand,
        CloseCustomCommand,
        PinSavedProgram,
        RenameSavedProgram,
        DeleteSavedProgram,
        SaveSavedProgram,
        ThreadActions,
        RenameThread,
        MoveThread,
        Bigger,
        Smaller,
        ActualSize,
        NewTheme,
        OpenThemes,
        Preview,
        FocusLatestToast,
        DismissToast
    ]
);

pub(crate) const TITLE: &str = "Kagan";

pub(crate) const NAV_CONTEXT: &str = "ReviewNav";

// A composer card closes on Tab instead of walking out and leaving itself open.
pub(crate) const CHAT_MENU: &str = "ChatMenu";

actions!(
    kagan,
    [
        About, Docs, Hide, HideOthers, ShowAll, Quit, Minimize, Zoom, Close
    ]
);
