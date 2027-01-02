use std::collections::BTreeMap;

use gpui::{Context, Entity, ListState, ScrollHandle, TouchPhase, Window};
use kg_domain::{
    Attachment, DiffFileView, DiffList, DiffScope, Link, PendingInteractionId, Program, ProjectId,
    ThreadId,
};
use kg_kit::component::input::{InputState, TextareaState};
use kg_kit::component::message_scroller::MessageScrollerState;
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::terminal::soft_keys::SoftKey;

use crate::client::RemoteSession;
use crate::navigation::{RootTab, ThreadTab};
use crate::pairing::{DeviceCredentials, PairingStatus, ReadyPair};
use crate::state::{PhoneModel, ThreadFilter};
use crate::theme::{PhoneThemeId, ThemeChoice};
use crate::view::composer::ChatComposerView;
use crate::view::gestures::SwipeActions;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ThreadActionSheet {
    Menu { id: ThreadId },
    Rename { id: ThreadId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NewThreadPickerSheet {
    Project,
    Program,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingModeConfirm {
    pub(super) option: String,
    pub(super) value: String,
    pub(super) name: String,
    pub(super) risky: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ComposerSheet {
    Mode { pending: Option<PendingModeConfirm> },
    ModelEffort,
    Attach,
    WorkspaceFiles,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ConfirmDialog {
    DeleteThread { id: ThreadId, title: String },
    ForgetHost { host_name: String },
}

#[derive(Clone, Debug)]
pub(super) struct DiffViewState {
    pub(super) thread_id: Option<ThreadId>,
    pub(super) scope: DiffScope,
    pub(super) wrap_lines: bool,
    pub(super) loading_list: bool,
    pub(super) list: Option<DiffList>,
    pub(super) list_error: Option<String>,
    pub(super) selected_path: Option<String>,
    pub(super) loading_file: bool,
    pub(super) file_view: Option<DiffFileView>,
    pub(super) file_error: Option<String>,
}

impl Default for DiffViewState {
    fn default() -> Self {
        Self {
            thread_id: None,
            scope: DiffScope::Uncommitted,
            wrap_lines: true,
            loading_list: false,
            list: None,
            list_error: None,
            selected_path: None,
            loading_file: false,
            file_view: None,
            file_error: None,
        }
    }
}

impl DiffViewState {
    pub(super) fn reset_for_thread(&mut self, id: ThreadId) {
        if self.thread_id.as_ref() != Some(&id) {
            let wrap = self.wrap_lines;
            *self = Self {
                thread_id: Some(id),
                wrap_lines: wrap,
                ..Self::default()
            };
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct NewThreadDraft {
    pub(super) project_id: Option<ProjectId>,
    pub(super) program: String,
    pub(super) link: Link,
    pub(super) programs: Vec<Program>,
    pub(super) loading_programs: bool,
    pub(super) submitting: bool,
    pub(super) error: Option<String>,
}

impl Default for NewThreadDraft {
    fn default() -> Self {
        Self {
            project_id: None,
            program: "claude".into(),
            link: Link::Acp,
            programs: Vec::new(),
            loading_programs: false,
            submitting: false,
            error: None,
        }
    }
}

pub(super) trait PhoneHost: Sized + 'static {
    fn model(&self) -> &PhoneModel;
    fn session(&self) -> Option<&RemoteSession>;
    fn credentials(&self) -> Option<&DeviceCredentials>;
    fn pairing_status(&self) -> &PairingStatus;
    fn approval_checking(&self) -> bool;
    fn uri_input(&self) -> &Entity<InputState>;
    fn alias_input(&self) -> &Entity<InputState>;
    fn label_input(&self) -> &Entity<InputState>;
    fn search_input(&self) -> &Entity<InputState>;
    fn threads_search_input(&self) -> &Entity<InputState>;
    fn new_title_input(&self) -> &Entity<InputState>;
    fn new_prompt_input(&self) -> &Entity<TextareaState>;
    fn file_filter_input(&self) -> &Entity<InputState>;
    fn file_filter_query(&self) -> &str;
    fn workspace_files(&self) -> &[String];
    fn loading_workspace_files(&self) -> bool;
    fn uri_error(&self) -> Option<&str>;
    fn label_error(&self) -> Option<&str>;
    fn pair_hint(&self) -> Option<&str>;
    fn pair_ready(&self) -> Option<&ReadyPair>;
    fn answering(&self) -> Option<&(PendingInteractionId, String)>;
    fn approval_errors(&self) -> &BTreeMap<PendingInteractionId, String>;
    fn answered_approvals(&self) -> &BTreeMap<PendingInteractionId, String>;
    fn copied_code_block(&self) -> Option<&str>;
    fn chat_scrolled_up(&self) -> bool;
    fn pair_scroll(&self) -> &ScrollHandle;
    fn new_thread_scroll(&self) -> &ScrollHandle;
    fn settings_scroll(&self) -> &ScrollHandle;
    fn threads_list_state(&self) -> &ListState;
    fn chat_scroller(&self) -> &Entity<MessageScrollerState>;
    fn composer(&self) -> &Entity<ChatComposerView>;
    fn swipe_state(&self) -> &SwipeActions;
    fn diff_state(&self) -> &DiffViewState;
    fn new_thread_draft(&self) -> &NewThreadDraft;
    fn host_label(&self) -> String;

    fn open_thread(&mut self, id: ThreadId, window: &mut Window, cx: &mut Context<Self>);
    fn go_back(&mut self, cx: &mut Context<Self>);
    fn open_new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn start_new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn open_new_thread_picker(&mut self, picker: NewThreadPickerSheet, cx: &mut Context<Self>);
    fn select_new_thread_project(&mut self, id: ProjectId, cx: &mut Context<Self>);
    fn select_new_thread_program(&mut self, command: String, acp: bool, cx: &mut Context<Self>);
    fn select_new_thread_link(&mut self, link: Link, cx: &mut Context<Self>);
    fn open_pair(&mut self, cx: &mut Context<Self>);
    fn start_qr_scan(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn paste_pairing_link(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn clear_uri_input(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn start_pairing(&mut self, cx: &mut Context<Self>);
    fn check_approval_now(&mut self, cx: &mut Context<Self>);
    fn cancel_awaiting_approval(&mut self, cx: &mut Context<Self>);
    fn retry_connection(&mut self, cx: &mut Context<Self>);
    fn request_forget_host(&mut self, cx: &mut Context<Self>);
    fn select_theme(
        &mut self,
        id: PhoneThemeId,
        choice: ThemeChoice,
        window: &Window,
        cx: &mut Context<Self>,
    );
    fn toggle_hide_empty_projects(&mut self, cx: &mut Context<Self>);
    fn toggle_internal_archived(&mut self, cx: &mut Context<Self>);
    fn set_thread_filter(&mut self, filter: ThreadFilter, cx: &mut Context<Self>);
    fn clear_threads_search(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn toggle_project(&mut self, id: ProjectId, cx: &mut Context<Self>);
    fn swipe_row_scroll(
        &mut self,
        id: ThreadId,
        dx: f32,
        dy: f32,
        phase: TouchPhase,
        cx: &mut Context<Self>,
    ) -> bool;
    fn close_swipe_row(&mut self, cx: &mut Context<Self>);
    fn archive_thread(&mut self, id: ThreadId, cx: &mut Context<Self>);
    fn unarchive_thread(&mut self, id: ThreadId, cx: &mut Context<Self>);
    fn start_thread_again(&mut self, id: ThreadId, cx: &mut Context<Self>);
    fn request_delete_thread(&mut self, id: ThreadId, cx: &mut Context<Self>);
    fn set_thread_tab(&mut self, tab: ThreadTab, cx: &mut Context<Self>);
    fn set_diff_scope(&mut self, scope: DiffScope, cx: &mut Context<Self>);
    fn toggle_diff_wrap(&mut self, cx: &mut Context<Self>);
    fn select_diff_file(&mut self, path: String, cx: &mut Context<Self>);
    fn refresh_diffs(&mut self, cx: &mut Context<Self>);
    fn clear_chat_search(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn step_chat_search(&mut self, step: Step, cx: &mut Context<Self>);
    fn scroll_chat_to_bottom(&mut self, cx: &mut Context<Self>);
    fn toggle_chat_row(&mut self, row_id: u64, row_index: usize, cx: &mut Context<Self>);
    fn mark_code_copied(&mut self, key: String, cx: &mut Context<Self>);
    fn unqueue_message(&mut self, id: ThreadId, message: u64, cx: &mut Context<Self>);
    fn steer_queued_message(&mut self, id: ThreadId, message: u64, cx: &mut Context<Self>);
    fn send_soft_key(&mut self, id: ThreadId, key: SoftKey, cx: &mut Context<Self>);
    fn answer_approval(
        &mut self,
        thread_id: Option<ThreadId>,
        interaction_id: PendingInteractionId,
        option_id: String,
        option_label: String,
        cx: &mut Context<Self>,
    );
    fn pick_mode_option(
        &mut self,
        option: String,
        value: String,
        name: String,
        risky: bool,
        cx: &mut Context<Self>,
    );
    fn apply_thread_option(&mut self, option: String, value: String, cx: &mut Context<Self>);
    fn queue_mode_switch(
        &mut self,
        option: String,
        value: String,
        name: String,
        risky: bool,
        cx: &mut Context<Self>,
    );
    fn open_workspace_files_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn pick_photo_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn stage_attachment(&mut self, attachment: Attachment, cx: &mut Context<Self>);
    fn close_composer_sheet(&mut self, cx: &mut Context<Self>);
    fn set_root_tab(&mut self, tab: RootTab, cx: &mut Context<Self>);
}
