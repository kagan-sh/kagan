use crate::kagan::screen::state::Center;
use crate::kagan::settings::nav::state::Category;
#[cfg(feature = "desktop")]
use crate::kagan::settings::plugins::state::Drafts;
use crate::kagan::{rules::RulesEditor, variables::Variables};
use gpui::actions;
use gpui::{Entity, FocusHandle, ScrollHandle, SharedString, Subscription, Task};
use kg_domain::NotifyLevel;
use kg_kit::component::input::InputState;
use std::path::PathBuf;

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent settings row or a read marker"
)]
pub(in crate::kagan) struct Prefs {
    pub(in crate::kagan) agent_integration: bool,
    pub(in crate::kagan) confirm_archive: bool,
    pub(in crate::kagan) notify: NotifyLevel,
    pub(in crate::kagan) plugin_status: bool,
    pub(in crate::kagan) update_check: bool,
    pub(in crate::kagan) copy_on_select: bool,
    pub(in crate::kagan) links_in_tab: bool,
    pub(in crate::kagan) chat_links_in_browser: bool,
    pub(in crate::kagan) setup_guide: Option<bool>,
    pub(in crate::kagan) delete_archived: bool,
    pub(in crate::kagan) agent_ready: Option<bool>,
    pub(in crate::kagan) kg_check: Option<Check>,
    pub(in crate::kagan) loaded: bool,
}

#[derive(Default)]
pub(in crate::kagan) struct ShortcutFilter {
    pub(in crate::kagan) changed: bool,
}

pub(in crate::kagan) struct SettingsState {
    pub(in crate::kagan) scroll: ScrollHandle,
    // The row a search result jumped to, until the search or the section changes.
    pub(in crate::kagan) marked: Option<SharedString>,
    pub(in crate::kagan) approvals: usize,
    #[cfg(feature = "desktop")]
    pub(in crate::kagan) drafts: Drafts,
    pub(in crate::kagan) keyboard: Recorder,
    pub(super) section: Category,
    // The center Settings covered: Close puts it back.
    pub(in crate::kagan) covered: Option<Center>,
    pub(in crate::kagan) cursor: usize,
    pub(in crate::kagan) query: Entity<InputState>,
    pub(super) _query_watch: Subscription,
    pub(in crate::kagan) shortcuts: Entity<InputState>,
    pub(in crate::kagan) shortcuts_filter: Entity<ShortcutFilter>,
    pub(super) _shortcuts_watch: [Subscription; 2],
    pub(in crate::kagan) list: FocusHandle,
    // The whole page: Tab keeps the keyboard inside it.
    pub(in crate::kagan) page: FocusHandle,
    pub(in crate::kagan) branch_prefix: Entity<InputState>,
    pub(super) _branch_watch: Subscription,
    pub(in crate::kagan) archive_days: Entity<InputState>,
    pub(super) _archive_days_watch: Subscription,
    pub(in crate::kagan) remote_uri: Entity<InputState>,
    pub(in crate::kagan) remote_alias: Entity<InputState>,
    pub(super) _remote_fields_watch: [Subscription; 2],
    pub(in crate::kagan) remote_notice: Option<SharedString>,
    pub(in crate::kagan) ui_font: Entity<FontSelect>,
    pub(in crate::kagan) terminal_font: Entity<FontSelect>,
    pub(super) _font_watch: [Subscription; 2],
    pub(in crate::kagan) variables: Entity<Variables>,
    pub(in crate::kagan) rules: Entity<RulesEditor>,
    pub(super) kg_lookup: Option<Task<()>>,
    pub(super) remote_watch: Option<Task<()>>,
    pub(super) remote_seen: Option<crate::remote::RemoteStatus>,
    pub(super) prefs_load: Option<Task<()>>,
    pub(super) prefs_loading: bool,
    pub(super) prefs_reload: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::kagan) enum PathCheck {
    OnPath,
    Missing,
    Unknown,
}

// Where kg sits next to kagan. The AppImage carries no kg, so it gets its own answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) enum Located {
    Beside(PathBuf),
    AppImage,
    Nowhere,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) struct Check {
    pub(in crate::kagan) path: PathCheck,
    pub(in crate::kagan) located: Located,
}

#[derive(Default)]
pub(in crate::kagan) struct FontSelect {
    pub(super) selected: String,
}

#[derive(Default)]
pub(in crate::kagan) struct Recorder {
    pub(in crate::kagan::settings) recording: Option<(String, Subscription)>,
    pub(in crate::kagan::settings) first: Option<String>,
    pub(in crate::kagan::settings) epoch: u64,
    pub(in crate::kagan::settings) fault: Option<(String, String)>,
    pub(in crate::kagan::settings) replace: Option<(String, String, String)>,
    pub(in crate::kagan::settings) freed: Option<(String, String)>,
}

actions!(
    settings,
    [
        CloseSettings,
        EscapeSettings,
        ActivateItem,
        NextItem,
        PreviousItem,
        OpenSection,
        NextControl,
        PreviousControl
    ]
);

pub(in crate::kagan) const ITEM: &str = "SettingsItem";

pub(super) const CONTEXT_SECTIONS: &str = "SettingsSections";
