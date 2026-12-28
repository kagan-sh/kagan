//! IDs, records, statuses, the `Op` the CLI and window share, and the theme file format. No GPUI.

#![forbid(unsafe_code)]

pub mod base64;
mod cron;
mod diff;
mod event;
mod fork;
mod grid;
pub mod hex;
mod id;
mod indicator;
mod keys;
mod layout;
mod notify;
mod op;
pub mod prefs;
pub use prefs::{PreferenceChanged, PreferenceScope};
mod preview;
mod program;
mod queue;
mod record;
pub mod semver;
pub mod svg;
#[cfg(test)]
mod tests;
mod text;
mod theme;
mod thread_refs;
mod update;

pub use cron::{Cron, CronError};
pub use diff::{
    ANNOTATION_BODY_MAX, ANNOTATIONS_PER_THREAD_MAX, AnnotationKind, BaseBranch, DiffAnnotation,
    DiffCommit, DiffFile, DiffFileView, DiffHunk, DiffLine, DiffLineKind, DiffList, DiffNote,
    DiffScope, DiffSide, DiffStatus, GitDetails, RepoChanges, RepoNote, RepoWorktree,
    ThreadDetails, ThreadRepo, format_notes,
};
pub use event::{
    APPROVE_ALL_MODE, ATTACHMENT_EMBED_MAX_BYTES, ATTACHMENT_LIMIT, ATTACHMENT_MAX_BYTES,
    Attachment, Event, EventKind, MODE_CATEGORY, MentionOf, MessageOrigin, ModeRisk,
    NoticeSeverity, PlanEntry, PlanStatus, Role, ThreadCommand, ThreadOption, ThreadOptionValue,
    ToolCall, ToolDiff, ToolKind, ToolLocation, ToolOutcome, ToolStatus, TurnOutcome, WorkKind,
    approve_all_option_value, ensure_approve_all_mode, is_approve_all_mode,
};
pub use fork::{CURSOR_MAX, Cursor, CursorError, ForkSource, Forks};
pub use grid::{
    Ansi, Cell, Grid, GridColor, GridCursor, LinkScheme, Motion, Mouse, Weight, ZeroWidth,
    link_scheme, links,
};
pub use id::{
    AutomationId, CONVERSATION_MAX, Conversation, ConversationError, EnvironmentId,
    PendingInteractionId, PluginId, ProjectId, SavedPromptId, SectionId, ThreadId, Timestamp,
};
pub use indicator::{ThreadActivity, ThreadIndicator};
pub use keys::{
    InvalidKeystrokeError, Keystroke, Modifiers, PROGRAM_KEY, for_window, function_key, host_os,
    is_known_key, os, parse_chord, parse_key,
};
pub use layout::{
    ActivityStripLayout, DrawerLayout, LayoutDensity, LayoutPreset, LayoutPresetError,
    MAX_LAYOUT_BYTES, SidebarLayout,
};
pub use notify::{NotifyLevel, NotifyReason, ThreadNotify};
#[cfg(unix)]
pub use op::SOCKET_PATH_MAX;
pub use op::{
    Appearance, Automation, AutomationOp, AutomationRun, AutomationTime, BranchList,
    BrowserConsoleEntry, BrowserControl, BrowserOp, BrowserSnapshot, BrowserTabView, BrowserView,
    CheckError, Clock, CommandGroup, ConfigOp, DEFAULT_THEME, DiagnosticsOp, DiffOp, DiffQuery,
    DropSide, EVENTS_PAGE, EVENTS_PAGE_MAX, EnvOp, EnvironmentOp, EnvironmentSpec, ExtraTerminal,
    FAILED_RUNS_LIMIT, FIXED_KEYS, FOLDER_IN_USE, FixedKey, GuideChapter, INSTRUCTIONS_MAX,
    INTERVAL_MAX, InstructionsOp, KEYMAP_VERSION, KeyContext, KeyPlatform, Keymap, KeymapAction,
    KeymapOp, LinkError, MAX_THREAD_HIERARCHY_DEPTH, Metadata, NotifyOp, OWN_THREAD, Op, OpError,
    OpResult, OptionChoice, Order, OutdatedPlugin, PageAction, PinnedSetup, PluginKeymap, PluginOp,
    PreferenceOp, ProgramOp, ProjectBranch, ProjectOp, RailAction, Run, RunKind, SCREEN_MAX_BYTES,
    SEARCH_DEFAULT, SEARCH_LIMIT, SEARCH_TEXT_MAX, SHORTCUTS, SavedPromptOp, SectionOp, SelectMode,
    SettingsOp, SetupConsent, SetupFile, Shortcut, ShortcutGroup, ShortcutScope, ShortcutWhen,
    Skill, SkillOp, SkillSource, SkillTemplate, SurfaceAct, SurfaceItem, SurfaceOp,
    SurfacePlacement, TERMINAL_COLS, TERMINAL_ROWS, TEXT_MAX, TerminalOp, ThemeOp, ThemeSettings,
    ThreadOp, TimeFlags, TurnOp, UI_PERSON_ONLY, UI_RESIZE_VISIBLE, UI_SCREENSHOT_UNAVAILABLE,
    UI_UNAVAILABLE, UiBounds, UiElement, UiOp, UiSnapshot, UpdateTarget, WaitOutcome, WindowOp,
    branch_slug, check, conflict, default_chord, expand_secondary, invalid_json, link_valid,
    overlaps, refused_env_name, valid_branch, valid_theme_choice, valid_theme_id,
    with_parent_clear, with_self,
};
pub use preview::{PreviewCut, PreviewFile, PreviewImageFormat, PreviewKind, PreviewOp};
pub use program::{
    AGENT_MARKS, CHAT_COMMANDS, ChatCommand, KNOWN_PROGRAMS, LISTED_WHEN_MISSING,
    PROGRAM_INSTALL_FOLDERS, Program, ProgramList, ProgramSource, ProviderCatalog,
    SAVED_ICON_MAX_BYTES, SAVED_NAME_MAX, SavedNameError, SavedProgram, SplitProgramError,
    agent_mark, chat_command, program_label, saved_name, split_program,
};
pub use queue::QueuedMessage;
pub use record::{
    ASK_TEXT_MAX_CHARS, AgentTool, ApprovalDetail, AskField, Environment, EnvironmentProvider,
    EnvironmentStatus, Found, GIT_SOURCE, IndexEntry, InteractionOption, Link, LogCounts,
    OptionRole, PendingInteraction, Plugin, PluginCommand, PluginLog, Project, ProjectKind,
    SavedPrompt, Section, Sidebar, Snippet, Thread, ThreadMark, ThreadRuntime, ThreadStatus,
    Visibility, archive_span, is_git_source, leaving_thread_ids, newest_first,
    order_sidebar_projects,
};
pub use text::{TITLE_MAX, unsafe_char};
pub use theme::{
    Color, Highlight, Look, MAX_THEME_BYTES, Palette, Radius, Space, TerminalColors, ThemeFile,
    ThemeFileError, TypeSizes,
};
pub use thread_refs::bare_ids;
pub use update::{InstallKind, InstallWhen, UpdateOp, UpdateState, UpdateStatus, WhatsNew};
