mod approvals;
mod changes;
mod chat;
pub mod composer;
pub mod gestures;
mod host;
pub mod markdown;
mod new_thread;
mod pairing;
mod settings;
mod sheets;
mod threads;
mod widgets;

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, BackGestureEvent, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ListAlignment, ListState, ParentElement as _, Pixels,
    Point, Render, ScrollEvent, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Subscription, Task, TouchPhase, Window, div, px,
};
use kg_client::ClientEvent;
use kg_domain::prefs::SIDEBAR_HIDE_EMPTY_PROJECTS;
use kg_domain::{
    Attachment, DiffOp, DiffQuery, DiffScope, EnvironmentSpec, Event, EventKind, Link, Op,
    OpResult, Order, PendingInteraction, PendingInteractionId, PreferenceOp, ProgramOp, ProjectId,
    Run, ThreadCommand, ThreadId, ThreadOp, ThreadOption, chat_command,
};
use kg_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use kg_kit::component::message_scroller::MessageScrollerState;
use kg_kit::component::{ActiveTheme as _, IconName, Sizable as _, ThemeMode, h_flex, v_flex};
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::client::UiClient as _;
use kg_ui_shared::design::{Button, radius};
use kg_ui_shared::terminal::soft_keys::SoftKey;
use kg_ui_shared::theme::{Tone, TypeScale as _};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::{Facts, Observed};

use crate::client::{
    ConnectionState, RemoteSession, friendly_error, is_awaiting_approval_error,
    scope_awaits_approval, unreachable_host_message,
};
use crate::media_picker::{MediaPickResult, present_photo_picker};
use crate::navigation::{RootTab, Route, ThreadTab};
use crate::pairing::{
    DeviceCredentials, KEYCHAIN_URL, PairingField, PairingLinkOutcome, PairingRequest,
    PairingStatus, ReadyPair, approval_poll_delay, evaluate_pairing_link, extract_pairing_url,
    ios_clipboard_has_content, read_ios_clipboard_text, short_host_id,
};
use crate::scanner::{QrScanResult, present_qr_scanner};
use crate::state::{AbsorbResult, PhoneModel, ThreadFilter};
use crate::theme::{PhoneThemeId, PhoneThemeSource, ThemeChoice};

use composer::{ChatComposerView, ComposerEvent, ComposerSync, QueuedModeSwitch};
use gestures::{BackSwipe, BackSwipeOutcome, SwipeActions};
use host::{
    ComposerSheet, ConfirmDialog, DiffViewState, NewThreadDraft, NewThreadPickerSheet,
    PendingModeConfirm, PhoneHost, ThreadActionSheet,
};
use widgets::{
    CTA, HEADER, PhoneExt, TAP, badge_mark, connection_status_badge, icon, icon_action, tab_facts,
};

#[cfg(not(test))]
use widgets::normalize_paste;
#[cfg(test)]
pub(crate) use widgets::{
    normalize_paste, one_line_preview, recency, status_icon_name, status_word, step_count_label,
    truncate_block,
};

const EVENTS_TAIL_LIMIT: u32 = 200;
const CHAT_ROW_HEIGHT_HINT: f32 = 72.0;

#[derive(Default)]
struct WorkspaceFilesState {
    files: Vec<String>,
    thread: Option<ThreadId>,
    loading: bool,
}

#[derive(Default)]
struct ChatScrollerTrack {
    thread: Option<ThreadId>,
    count: usize,
    scrolled_up: bool,
}

struct AppInputs {
    uri: Entity<InputState>,
    alias: Entity<InputState>,
    label: Entity<InputState>,
    search: Entity<InputState>,
    threads_search: Entity<InputState>,
    rename: Entity<InputState>,
    new_title: Entity<InputState>,
    new_prompt: Entity<TextareaState>,
    file_filter: Entity<InputState>,
}

pub struct PhoneApp {
    model: PhoneModel,
    theme_source: Option<PhoneThemeSource>,
    session: Option<RemoteSession>,
    credentials: Option<DeviceCredentials>,
    persist_credentials: bool,
    pairing_status: PairingStatus,
    approval_task: Option<Task<()>>,
    approval_checking: bool,
    uri_input: Entity<InputState>,
    alias_input: Entity<InputState>,
    label_input: Entity<InputState>,
    search_input: Entity<InputState>,
    threads_search_input: Entity<InputState>,
    rename_input: Entity<InputState>,
    new_title_input: Entity<InputState>,
    new_prompt_input: Entity<TextareaState>,
    file_filter_input: Entity<InputState>,
    file_filter_query: String,
    workspace_files: WorkspaceFilesState,
    uri_error: Option<String>,
    label_error: Option<String>,
    pair_hint: Option<String>,
    pair_ready: Option<ReadyPair>,
    notice: Option<String>,
    answering: Option<(PendingInteractionId, String)>,
    approval_errors: BTreeMap<PendingInteractionId, String>,
    answered_approvals: BTreeMap<PendingInteractionId, String>,
    copied_code_block: Option<String>,
    copied_code_task: Option<Task<()>>,
    sending_prompt: bool,
    queued_mode: Option<QueuedModeSwitch>,
    watched_thread: Option<(ThreadId, bool)>,
    loading_older_for: Option<ThreadId>,
    swipe_state: SwipeActions,
    back_swipe: BackSwipe,
    thread_sheet: Option<ThreadActionSheet>,
    new_thread_picker: Option<NewThreadPickerSheet>,
    composer_sheet: Option<ComposerSheet>,
    confirm_dialog: Option<ConfirmDialog>,
    diff_state: DiffViewState,
    new_thread_draft: NewThreadDraft,
    events_task: Option<Task<()>>,
    open_urls_task: Option<Task<()>>,
    qr_scan_task: Option<Task<()>>,
    media_pick_task: Option<Task<()>>,
    pair_scroll: ScrollHandle,
    new_thread_scroll: ScrollHandle,
    settings_scroll: ScrollHandle,
    threads_list_state: ListState,
    threads_list_count: usize,
    chat_scroller: Entity<MessageScrollerState>,
    chat_track: ChatScrollerTrack,
    composer: Entity<ChatComposerView>,
    last_ime_bottom: Pixels,
    _input_subs: Vec<Subscription>,
    _chat_scroller_sub: Subscription,
    _composer_sub: Subscription,
}

impl std::fmt::Debug for PhoneApp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PhoneApp")
            .field("model", &self.model)
            .field("pairing_status", &self.pairing_status)
            .finish_non_exhaustive()
    }
}

impl PhoneApp {
    #[must_use]
    pub fn new(
        initial: Option<DeviceCredentials>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_theme(initial, None, window, cx)
    }

    fn make_inputs(window: &mut Window, cx: &mut Context<Self>) -> AppInputs {
        let label = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("iPhone");
            input.set_value("iPhone", window, cx);
            input
        });
        AppInputs {
            uri: Self::make_input("kagan://pair?...", window, cx),
            alias: Self::make_input("Optional, e.g. Work Mac", window, cx),
            label,
            search: Self::make_search_input("Find in thread", window, cx),
            threads_search: Self::make_search_input("Search projects & threads", window, cx),
            rename: Self::make_input("Thread title", window, cx),
            new_title: Self::make_input("Optional title", window, cx),
            new_prompt: Self::make_textarea(2, "What should this thread work on?", window, cx),
            file_filter: Self::make_search_input("Filter files", window, cx),
        }
    }

    #[must_use]
    pub fn with_theme(
        initial: Option<DeviceCredentials>,
        theme_source: Option<PhoneThemeSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let inputs = Self::make_inputs(window, cx);
        let chat_scroller = cx.new(|cx| {
            MessageScrollerState::new(0, cx).with_uniform_item_height(px(CHAT_ROW_HEIGHT_HINT))
        });
        let composer = cx.new(|cx| ChatComposerView::new(window, cx));
        let mut input_subs = Self::bind_input_subscriptions(&inputs, window, cx);
        input_subs.push(Self::subscribe_search(&inputs.search, window, cx));
        input_subs.extend(Self::subscribe_keyboard_focus(&inputs, window, cx));
        let chat_scroller_sub = Self::observe_chat_scroller(&chat_scroller, cx);
        let composer_sub = cx.subscribe_in(&composer, window, |this, _, event, window, cx| {
            this.handle_composer_event(event, window, cx);
        });

        let mut app = Self {
            model: PhoneModel::new(),
            theme_source,
            session: None,
            credentials: None,
            persist_credentials: false,
            pairing_status: PairingStatus::Idle,
            approval_task: None,
            approval_checking: false,
            uri_input: inputs.uri,
            alias_input: inputs.alias,
            label_input: inputs.label,
            search_input: inputs.search,
            threads_search_input: inputs.threads_search,
            rename_input: inputs.rename,
            new_title_input: inputs.new_title,
            new_prompt_input: inputs.new_prompt,
            file_filter_input: inputs.file_filter,
            file_filter_query: String::new(),
            workspace_files: WorkspaceFilesState::default(),
            uri_error: None,
            label_error: None,
            pair_hint: None,
            pair_ready: None,
            notice: None,
            answering: None,
            approval_errors: BTreeMap::new(),
            answered_approvals: BTreeMap::new(),
            copied_code_block: None,
            copied_code_task: None,
            sending_prompt: false,
            queued_mode: None,
            watched_thread: None,
            loading_older_for: None,
            swipe_state: SwipeActions::new(),
            back_swipe: BackSwipe::new(),
            thread_sheet: None,
            new_thread_picker: None,
            composer_sheet: None,
            confirm_dialog: None,
            diff_state: DiffViewState::default(),
            new_thread_draft: NewThreadDraft::default(),
            events_task: None,
            open_urls_task: None,
            qr_scan_task: None,
            media_pick_task: None,
            pair_scroll: ScrollHandle::new(),
            new_thread_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            threads_list_state: ListState::new(0, ListAlignment::Top, px(320.0)),
            threads_list_count: 0,
            chat_scroller,
            chat_track: ChatScrollerTrack::default(),
            composer,
            last_ime_bottom: px(0.0),
            _input_subs: input_subs,
            _chat_scroller_sub: chat_scroller_sub,
            _composer_sub: composer_sub,
        };
        if let Some(credentials) = initial {
            app.model
                .navigation
                .replace_root(Route::Root(RootTab::Threads));
            app.connect_credentials(credentials, cx);
        }
        app
    }

    fn observe_chat_scroller(
        chat_scroller: &Entity<MessageScrollerState>,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.observe(chat_scroller, |this, scroller, cx| {
            let state = scroller.read(cx);
            let scrolled_up = state.is_scrolled_up();
            let near_top = state.item_count() > 0 && state.logical_scroll_top().item_ix <= 2;
            let flipped = this.chat_track.scrolled_up != scrolled_up;
            this.chat_track.scrolled_up = scrolled_up;
            if near_top {
                this.maybe_load_older_events(cx);
            }
            if flipped {
                cx.notify();
            }
        })
    }

    pub fn enable_keychain_persistence(&mut self, cx: &mut Context<Self>) {
        self.persist_credentials = true;
        if self.credentials.is_some() || self.session.is_some() {
            return;
        }
        let read = cx.read_credentials(KEYCHAIN_URL);
        cx.spawn(async move |this, cx| {
            let Ok(Some((_user, bytes))) = read.await else {
                return;
            };
            let Some(credentials) = DeviceCredentials::from_keychain_bytes(&bytes) else {
                return;
            };
            _ = this.update(cx, |this, cx| {
                if this.credentials.is_none()
                    && this.session.is_none()
                    && matches!(this.pairing_status, PairingStatus::Idle)
                {
                    this.model
                        .navigation
                        .replace_root(Route::Root(RootTab::Threads));
                    this.connect_credentials(credentials, cx);
                }
            });
        })
        .detach();
    }

    fn save_credentials_to_keychain(&self, creds: &DeviceCredentials, cx: &mut Context<Self>) {
        if !self.persist_credentials {
            return;
        }
        if let Ok(bytes) = creds.to_keychain_bytes() {
            cx.write_credentials(KEYCHAIN_URL, &creds.device_id, &bytes)
                .detach();
        }
    }

    fn clear_credentials_from_keychain(&self, cx: &mut Context<Self>) {
        if !self.persist_credentials {
            return;
        }
        cx.delete_credentials(KEYCHAIN_URL).detach();
    }

    fn make_input(
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
    }

    fn make_search_input(
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .input_action(gpui::TextInputAction::Search)
        })
    }

    fn make_textarea(
        min_rows: usize,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(min_rows, 5)
                .placeholder(placeholder)
        })
    }

    fn bind_input_subscriptions(
        inputs: &AppInputs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let uri_sub = cx.subscribe_in(&inputs.uri, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.uri_error = None;
                this.pair_hint = None;
                this.pair_ready = None;
                if matches!(this.pairing_status, PairingStatus::Failed(_)) {
                    this.pairing_status = PairingStatus::Idle;
                }
                cx.notify();
            }
        });
        let label_sub = cx.subscribe_in(&inputs.label, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.label_error = None;
                cx.notify();
            }
        });
        let threads_search_sub =
            cx.subscribe_in(&inputs.threads_search, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = this.threads_search_input.read(cx).value().to_string();
                    this.model.set_threads_search_query(query);
                    this.swipe_state.close();
                    this.sync_threads_list(true);
                    cx.notify();
                }
            });
        let rename_sub = cx.subscribe_in(&inputs.rename, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some(ThreadActionSheet::Rename { id }) = this.thread_sheet.clone()
            {
                this.submit_rename(id, cx);
            }
        });
        let file_filter_sub =
            cx.subscribe_in(&inputs.file_filter, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.file_filter_query = this.file_filter_input.read(cx).value().to_string();
                    cx.notify();
                }
            });
        vec![
            uri_sub,
            label_sub,
            threads_search_sub,
            rename_sub,
            file_filter_sub,
        ]
    }

    fn subscribe_keyboard_focus(
        inputs: &AppInputs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let alias_sub = cx.subscribe_in(&inputs.alias, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Focus) {
                this.pair_scroll.scroll_to_bottom();
                cx.notify();
            }
        });
        let label_sub = cx.subscribe_in(&inputs.label, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Focus) {
                this.pair_scroll.scroll_to_bottom();
                cx.notify();
            }
        });
        let title_sub = cx.subscribe_in(&inputs.new_title, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Focus) {
                this.new_thread_scroll.scroll_to_bottom();
                cx.notify();
            }
        });
        let prompt_sub = cx.subscribe_in(&inputs.new_prompt, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Focus) {
                this.new_thread_scroll.scroll_to_bottom();
                cx.notify();
            }
        });
        vec![alias_sub, label_sub, title_sub, prompt_sub]
    }

    fn subscribe_search(
        search_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(search_input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => {
                let query = this.search_input.read(cx).value().to_string();
                let _ = this.model.set_search_query(query);
                this.scroll_to_active_match(cx);
                cx.notify();
            }
            InputEvent::PressEnter { shift, .. } => {
                let step = if *shift { Step::Previous } else { Step::Next };
                let _ = this.model.step_search(step);
                this.scroll_to_active_match(cx);
                cx.notify();
            }
            _ => {}
        })
    }

    fn handle_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::DraftChanged { thread_id, text } => {
                self.model.set_draft(thread_id, text.clone());
            }
            ComposerEvent::SendPrompt {
                thread_id,
                text,
                attachments,
            } => {
                self.send_prompt_payload(
                    thread_id.clone(),
                    text.clone(),
                    attachments.clone(),
                    window,
                    cx,
                );
            }
            ComposerEvent::StopThread { thread_id } => {
                self.stop_or_cancel_thread(thread_id.clone(), cx);
            }
            ComposerEvent::OpenModeSheet => {
                self.composer_sheet = Some(ComposerSheet::Mode { pending: None });
                cx.notify();
            }
            ComposerEvent::OpenModelEffortSheet => {
                self.composer_sheet = Some(ComposerSheet::ModelEffort);
                cx.notify();
            }
            ComposerEvent::OpenAttachSheet => {
                self.composer_sheet = Some(ComposerSheet::Attach);
                cx.notify();
            }
            ComposerEvent::RequestWorkspaceFiles { thread_id } => {
                self.fetch_workspace_files(thread_id.clone(), cx);
            }
        }
    }

    fn sync_threads_list(&mut self, reset_scroll: bool) {
        let next_count = threads::threads_list_item_count(&self.model);
        if reset_scroll || next_count == 0 {
            self.threads_list_state.reset(next_count);
        } else if next_count != self.threads_list_count {
            self.threads_list_state
                .splice(0..self.threads_list_count, next_count);
        } else {
            self.threads_list_state.remeasure();
        }
        self.threads_list_count = next_count;
    }

    fn sync_composer(&self, dock_bottom: Pixels, cx: &mut Context<Self>) {
        let active_id = self.model.active_thread_id().cloned();
        let (options, commands) = active_id
            .as_ref()
            .and_then(|id| self.model.transcript(id))
            .map_or_else(
                || (Vec::new(), Vec::new()),
                |t| (t.options.clone(), t.commands.clone()),
            );
        let working = active_id
            .as_ref()
            .is_some_and(|id| self.model.is_thread_working(id));
        let projects: Vec<(ProjectId, String)> = self
            .model
            .snapshot
            .projects
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let threads: Vec<(ThreadId, String, Option<String>)> = self
            .model
            .snapshot
            .threads
            .iter()
            .filter(|t| {
                t.archived_at.is_none()
                    && Some(&t.id) != active_id.as_ref()
                    && t.visibility == kg_domain::Visibility::Visible
            })
            .map(|t| {
                let project = self
                    .model
                    .snapshot
                    .projects
                    .iter()
                    .find(|p| p.id == t.project_id)
                    .map(|p| p.name.clone());
                (t.id.clone(), t.title.clone(), project)
            })
            .collect();
        let sync = ComposerSync {
            thread_id: active_id,
            connected: self.model.connection.is_connected(),
            working,
            sending: self.sending_prompt,
            dock_bottom,
            theme_id: self.model.theme_id,
            options,
            commands,
            queued_mode: self.queued_mode.clone(),
            threads,
            projects,
        };
        self.composer.update(cx, |composer, cx| {
            composer.sync_state(sync, cx);
        });
    }

    #[must_use]
    pub fn model(&self) -> &PhoneModel {
        &self.model
    }

    pub fn bind_open_urls(
        &mut self,
        rx: async_channel::Receiver<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_urls_task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(urls) = rx.recv().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        let _ = this.handle_open_urls(&urls, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub fn handle_open_urls(
        &mut self,
        urls: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(url) = extract_pairing_url(urls) else {
            return false;
        };
        self.apply_pairing_link(url, window, cx);
        true
    }

    pub fn handle_qr_scan_result(
        &mut self,
        result: QrScanResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            QrScanResult::Scanned(raw) => self.apply_pairing_link(&raw, window, cx),
            QrScanResult::Cancelled => {}
            QrScanResult::Unavailable(message) => {
                self.pair_hint = Some(message);
                cx.notify();
            }
        }
    }

    fn apply_pairing_link(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.model.navigation.current(), Route::Pair) {
            self.unwatch_active();
            self.model.navigation.push(Route::Pair);
        }
        if matches!(self.pairing_status, PairingStatus::Failed(_)) {
            self.pairing_status = PairingStatus::Idle;
        }
        let outcome = evaluate_pairing_link(raw);
        let uri_text = match &outcome {
            PairingLinkOutcome::Ready { uri, .. } | PairingLinkOutcome::Invalid { uri, .. } => {
                uri.clone()
            }
        };
        self.uri_input
            .update(cx, |state, cx| state.set_value(uri_text, window, cx));
        match outcome {
            PairingLinkOutcome::Ready {
                host_id, endpoint, ..
            } => {
                self.uri_error = None;
                self.pair_hint = None;
                self.pair_ready = Some(ReadyPair {
                    host_id,
                    endpoint,
                    replacing_active: self.session.is_some(),
                });
            }
            PairingLinkOutcome::Invalid { error, .. } => {
                self.pair_ready = None;
                self.pair_hint = None;
                self.uri_error = Some(error);
            }
        }
        cx.notify();
    }

    pub fn connect_credentials(&mut self, credentials: DeviceCredentials, cx: &mut Context<Self>) {
        self.credentials = Some(credentials.clone());
        self.model.connection = ConnectionState::Connecting;
        self.notice = None;
        self.answering = None;
        cx.spawn(async move |this, cx| {
            let result = RemoteSession::connect(credentials).await;
            _ = this.update(cx, |this, cx| match result {
                Ok(session) => this.attach_session(session, cx),
                Err(error) => {
                    this.model.connection = ConnectionState::Failed(friendly_error(&error));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn unwatch_active(&mut self) {
        if let Some((thread_id, watched_terminal)) = self.watched_thread.take()
            && let Some(session) = &self.session
        {
            session.unwatch_thread(&thread_id);
            if watched_terminal {
                session.unwatch_terminal(&thread_id, None);
            }
        }
    }

    fn sync_chat_scroller(
        &mut self,
        id: &ThreadId,
        dirty: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let count = self
            .model
            .transcript(id)
            .map_or(0, |transcript| transcript.rows.len());
        let same_thread = self.chat_track.thread.as_ref() == Some(id);
        let did_reset = !same_thread || count < self.chat_track.count;
        if did_reset {
            self.chat_track.thread = Some(id.clone());
            self.chat_track.count = count;
            self.chat_track.scrolled_up = false;
            self.chat_scroller
                .update(cx, |scroller, cx| scroller.reset(count, cx));
        } else if count > self.chat_track.count {
            let delta = count - self.chat_track.count;
            self.chat_track.count = count;
            self.chat_scroller.update(cx, |scroller, cx| {
                let _ = scroller.append(delta, cx);
            });
        }
        if !did_reset && let Some(range) = dirty {
            let start = range.start.min(count);
            let end = range.end.min(count);
            if start < end {
                self.chat_scroller.update(cx, |scroller, cx| {
                    let _ = scroller.remeasure_items(start..end, cx);
                });
            }
        }
    }

    fn fetch_thread_tail(session: &RemoteSession, id: ThreadId, cx: &mut Context<Self>) {
        let load_tail = session.dispatch(
            Op::Thread(ThreadOp::Events {
                id: id.clone(),
                after_seq: None,
                before_seq: None,
                limit: Some(EVENTS_TAIL_LIMIT),
                order: Some(Order::Desc),
                kind: None,
                all: false,
            }),
            cx,
        );
        let load_options = session.dispatch(
            Op::Thread(ThreadOp::Events {
                id: id.clone(),
                after_seq: None,
                before_seq: None,
                limit: Some(1),
                order: Some(Order::Desc),
                kind: Some("options".into()),
                all: false,
            }),
            cx,
        );
        let load_commands = session.dispatch(
            Op::Thread(ThreadOp::Events {
                id: id.clone(),
                after_seq: None,
                before_seq: None,
                limit: Some(1),
                order: Some(Order::Desc),
                kind: Some("commands".into()),
                all: false,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let tail_res = load_tail.await;
            let opt_res = load_options.await;
            let cmd_res = load_commands.await;
            match tail_res {
                Ok(OpResult::Events(mut events)) => {
                    let has_older = events.len() >= EVENTS_TAIL_LIMIT as usize;
                    events.reverse();
                    let offered_options = extract_latest_options(opt_res.ok());
                    let offered_commands = extract_latest_commands(cmd_res.ok());
                    _ = this.update(cx, |this, cx| {
                        this.model.seed_events_page(
                            &id,
                            &events,
                            offered_options,
                            offered_commands,
                            has_older,
                        );
                        if this.model.active_thread_id() == Some(&id) {
                            this.sync_chat_scroller(&id, None, cx);
                            this.chat_scroller
                                .update(cx, MessageScrollerState::scroll_to_end);
                        }
                        cx.notify();
                    });
                }
                Ok(_) => {}
                Err(error) => {
                    _ = this.update(cx, |this, cx| {
                        this.notice = Some(error.to_string());
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn maybe_load_older_events(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.model.active_thread_id().cloned() else {
            return;
        };
        if !self.model.has_older_events(&id) || self.loading_older_for.as_ref() == Some(&id) {
            return;
        }
        let Some(oldest_seq) = self.model.oldest_seq(&id) else {
            return;
        };
        let Some(session) = self.session.clone() else {
            return;
        };
        self.loading_older_for = Some(id.clone());
        let task = session.dispatch(
            Op::Thread(ThreadOp::Events {
                id: id.clone(),
                after_seq: None,
                before_seq: Some(oldest_seq),
                limit: Some(EVENTS_TAIL_LIMIT),
                order: Some(Order::Desc),
                kind: None,
                all: false,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                if this.loading_older_for.as_ref() == Some(&id) {
                    this.loading_older_for = None;
                }
                if let Ok(OpResult::Events(mut events)) = result {
                    let has_older = events.len() >= EVENTS_TAIL_LIMIT as usize;
                    events.reverse();
                    let added = this.model.prepend_older_events(&id, &events, has_older);
                    if added > 0 && this.model.active_thread_id() == Some(&id) {
                        this.chat_track.count += added;
                        this.chat_scroller.update(cx, |scroller, cx| {
                            let _ = scroller.splice(0..0, added, cx);
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn scroll_to_active_match(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.model.active_thread_id().cloned() else {
            return;
        };
        self.sync_chat_scroller(&id, None, cx);
        let Some((index, group_id)) = self.model.current_match_row_index(&id) else {
            return;
        };
        if let Some(group_id) = group_id {
            self.model.expand_row(group_id);
            self.chat_scroller.update(cx, |scroller, cx| {
                let _ = scroller.remeasure_items(index..index + 1, cx);
            });
        }
        self.chat_scroller.update(cx, |scroller, cx| {
            let _ = scroller.scroll_to_item(index, cx);
        });
    }

    fn load_hide_empty_preference(session: &RemoteSession, cx: &mut Context<Self>) {
        let task = session.dispatch(
            Op::Preference(PreferenceOp::Get {
                key: SIDEBAR_HIDE_EMPTY_PROJECTS.to_owned(),
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            if let Ok(OpResult::Setting(serde_json::Value::Bool(hide))) = task.await {
                _ = this.update(cx, |this, cx| {
                    this.model.set_hide_empty_projects(hide);
                    this.sync_threads_list(false);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn drive_pairing_connect(&mut self, cx: &mut Context<Self>) {
        let Some(credentials) = self.credentials.clone() else {
            return;
        };
        self.approval_task = None;
        self.approval_checking = true;
        self.approval_task = Some(cx.spawn(async move |this, cx| {
            let mut attempt: u32 = 0;
            loop {
                let result = RemoteSession::connect(credentials.clone()).await;
                let keep = this
                    .update(cx, |this, cx| match result {
                        Ok(session) if scope_awaits_approval(session.scope()) => {
                            session.close();
                            this.approval_checking = false;
                            if this.pairing_status.is_awaiting_approval() {
                                this.pairing_status.set_unreachable(None);
                            } else {
                                this.pairing_status =
                                    PairingStatus::awaiting_approval(&credentials);
                            }
                            cx.notify();
                            true
                        }
                        Ok(session) => {
                            this.approval_checking = false;
                            this.pairing_status = PairingStatus::Idle;
                            this.attach_session(session, cx);
                            false
                        }
                        Err(error) if is_awaiting_approval_error(&error) => {
                            this.approval_checking = false;
                            if this.pairing_status.is_awaiting_approval() {
                                this.pairing_status.set_unreachable(None);
                            } else {
                                this.pairing_status =
                                    PairingStatus::awaiting_approval(&credentials);
                            }
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            this.approval_checking = false;
                            let message = unreachable_host_message(&error)
                                .map_or_else(|| friendly_error(&error), str::to_owned);
                            if this.pairing_status.is_awaiting_approval() {
                                this.pairing_status.set_unreachable(Some(message));
                                cx.notify();
                                true
                            } else {
                                this.pairing_status = PairingStatus::Failed(message);
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
                let delay = approval_poll_delay(attempt);
                attempt = attempt.saturating_add(1);
                cx.background_executor().timer(delay).await;
            }
        }));
    }

    fn attach_session(&mut self, session: RemoteSession, cx: &mut Context<Self>) {
        self.approval_task = None;
        self.approval_checking = false;
        self.unwatch_active();
        if let Some(previous) = self.session.take() {
            previous.close();
        }
        let creds = session.credentials().clone();
        let host_id = creds.host_id.clone();
        self.save_credentials_to_keychain(&creds, cx);
        self.credentials = Some(creds);
        self.model.apply_snapshot(session.snapshot());
        self.model.connection = ConnectionState::Connected { host_id };
        self.notice = None;
        self.pair_ready = None;
        self.answering = None;
        self.thread_sheet = None;
        self.new_thread_picker = None;
        self.composer_sheet = None;
        self.confirm_dialog = None;
        self.approval_errors.clear();
        self.answered_approvals.clear();
        self.model
            .navigation
            .replace_root(Route::Root(RootTab::Threads));
        self.settings_scroll.set_offset(Point::default());
        self.sync_threads_list(true);
        Self::load_hide_empty_preference(&session, cx);
        let mut stream = session.events();
        self.session = Some(session);
        self.events_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = stream.recv().await {
                if this
                    .update(cx, |this, cx| this.handle_client_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn forget_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unwatch_active();
        if let Some(session) = self.session.take() {
            session.close();
        }
        self.clear_credentials_from_keychain(cx);
        self.events_task = None;
        self.approval_task = None;
        self.approval_checking = false;
        self.credentials = None;
        self.model.connection = ConnectionState::Disconnected;
        self.pairing_status = PairingStatus::Idle;
        self.uri_error = None;
        self.label_error = None;
        self.pair_hint = None;
        self.pair_ready = None;
        self.notice = None;
        self.answering = None;
        self.thread_sheet = None;
        self.new_thread_picker = None;
        self.composer_sheet = None;
        self.confirm_dialog = None;
        self.queued_mode = None;
        self.swipe_state.close();
        self.back_swipe.reset();
        self.approval_errors.clear();
        self.answered_approvals.clear();
        self.sending_prompt = false;
        self.model.clear_drafts();
        self.model.close_search();
        self.model.set_threads_search_query(String::new());
        self.model.ctrl_active = false;
        self.pair_scroll.set_offset(Point::default());
        self.model.navigation.replace_root(Route::Pair);
        self.sync_threads_list(true);
        self.uri_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.alias_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.label_input
            .update(cx, |i, cx| i.set_value("iPhone", window, cx));
        self.composer
            .update(cx, |c, cx| c.clear_after_send(window, cx));
        self.threads_search_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        cx.notify();
    }

    fn prune_approval_state(&mut self) {
        let live: Vec<PendingInteractionId> = self
            .model
            .snapshot
            .pending_interactions
            .iter()
            .chain(self.model.snapshot.standalone_approvals.iter())
            .map(|item| item.id.clone())
            .collect();
        self.approval_errors.retain(|id, _| live.contains(id));
        self.answered_approvals.retain(|id, _| live.contains(id));
    }

    fn handle_client_event(&mut self, event: ClientEvent, cx: &mut Context<Self>) {
        match event {
            ClientEvent::Connected { host_id, .. } => {
                self.model.connection = ConnectionState::Connected { host_id };
                if let Some(session) = &self.session {
                    self.model.apply_snapshot(session.snapshot());
                    self.prune_approval_state();
                    self.sync_threads_list(false);
                }
            }
            ClientEvent::Disconnected { reason } => {
                self.model.connection = ConnectionState::Reconnecting { reason };
            }
            ClientEvent::Snapshot { .. }
            | ClientEvent::Workspace { .. }
            | ClientEvent::Resynced { .. }
            | ClientEvent::Pending { .. } => {
                if let Some(session) = &self.session {
                    self.model.apply_snapshot(session.snapshot());
                    self.prune_approval_state();
                    self.sync_threads_list(false);
                }
            }
            ClientEvent::ThreadEvent { thread_id, event } => {
                if let AbsorbResult::Applied { dirty } = self.model.absorb_event(&thread_id, &event)
                    && self.model.active_thread_id() == Some(&thread_id)
                {
                    self.sync_chat_scroller(&thread_id, dirty, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn load_diffs(&mut self, id: ThreadId, scope: DiffScope, cx: &mut Context<Self>) {
        self.diff_state.thread_id = Some(id.clone());
        self.diff_state.scope = scope;
        self.diff_state.loading_list = true;
        self.diff_state.list_error = None;
        self.diff_state.selected_path = None;
        self.diff_state.file_view = None;
        self.diff_state.file_error = None;
        let Some(session) = self.session.clone() else {
            self.diff_state.loading_list = false;
            self.diff_state.list_error = Some("Not connected to host".into());
            cx.notify();
            return;
        };
        let task = session.dispatch(
            Op::Diff(DiffOp::List {
                query: DiffQuery::new(id.clone(), scope),
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                if this.diff_state.thread_id.as_ref() != Some(&id) || this.diff_state.scope != scope
                {
                    return;
                }
                this.diff_state.loading_list = false;
                match result {
                    Ok(OpResult::Diff(list)) => {
                        this.diff_state.list = Some(list);
                        this.diff_state.list_error = None;
                    }
                    Ok(_) => {
                        this.diff_state.list_error = Some("Unexpected diff response".into());
                    }
                    Err(error) => {
                        this.diff_state.list_error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn fetch_workspace_files(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        if self.workspace_files.thread.as_ref() == Some(&id)
            && (!self.workspace_files.files.is_empty() || self.workspace_files.loading)
        {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        self.workspace_files.thread = Some(id.clone());
        self.workspace_files.loading = true;
        let task = session.dispatch(Op::Thread(ThreadOp::Files { id: id.clone() }), cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                if this.workspace_files.thread.as_ref() != Some(&id) {
                    return;
                }
                this.workspace_files.loading = false;
                if let Ok(OpResult::Files(paths)) = result {
                    let files: Vec<String> = paths
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    this.workspace_files.files.clone_from(&files);
                    this.composer.update(cx, |composer, cx| {
                        composer.set_workspace_files(&id, files, cx);
                    });
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_programs_for_new_thread(
        &mut self,
        project_id: Option<ProjectId>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let requested_project = project_id.clone();
        self.new_thread_draft.loading_programs = true;
        let task = session.dispatch(Op::Program(ProgramOp::Discover { project_id }), cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                if this.new_thread_draft.project_id != requested_project
                    || !matches!(this.model.navigation.current(), Route::NewThread)
                {
                    return;
                }
                this.new_thread_draft.loading_programs = false;
                if let Ok(OpResult::Programs(list)) = result {
                    if let Some(default_cmd) = list
                        .default
                        .clone()
                        .or_else(|| list.agent().map(|program| program.command.clone()))
                    {
                        let acp = list
                            .programs
                            .iter()
                            .find(|program| program.command == default_cmd)
                            .is_some_and(|program| program.acp)
                            || chat_command(&default_cmd).is_some();
                        this.new_thread_draft.program = default_cmd;
                        this.new_thread_draft.link = if acp { Link::Acp } else { Link::Terminal };
                    }
                    this.new_thread_draft.programs = list.programs;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn dispatch_with_notice(&mut self, op: Op, error_prefix: &'static str, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            self.notice = Some("Not connected to host".into());
            cx.notify();
            return;
        };
        let task = session.dispatch(op, cx);
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                _ = this.update(cx, |this, cx| {
                    this.notice = Some(format!("{error_prefix}: {error}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn stop_or_cancel_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        let link = self
            .model
            .thread(&id)
            .map_or(Link::Acp, |thread| thread.link);
        let op = match link {
            Link::Acp => ThreadOp::Cancel { id },
            Link::Terminal => ThreadOp::Stop { id },
        };
        self.dispatch_with_notice(Op::Thread(op), "Couldn't stop thread", cx);
    }

    fn send_prompt_payload(
        &mut self,
        id: ThreadId,
        text: String,
        attachments: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending_prompt || self.model.is_thread_archived(&id) {
            return;
        }
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        let Some(session) = self.session.clone() else {
            self.notice = Some("Not connected to host".into());
            cx.notify();
            return;
        };
        if let Some(queued) = self.queued_mode.take() {
            session
                .dispatch(
                    Op::Thread(ThreadOp::Option {
                        id: id.clone(),
                        option: queued.option,
                        value: queued.value,
                    }),
                    cx,
                )
                .detach();
        }
        self.sending_prompt = true;
        self.notice = None;
        let sent_id = id.clone();
        self.model.set_draft(&sent_id, text.clone());
        let task = session.dispatch(
            Op::Thread(ThreadOp::Input {
                id,
                terminal: None,
                text,
                attachments,
            }),
            cx,
        );
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                this.sending_prompt = false;
                match result {
                    Ok(_) => {
                        this.model.clear_draft(&sent_id);
                        if this.model.active_thread_id() == Some(&sent_id) {
                            _ = window_handle.update(cx, |_, window, cx| {
                                this.composer
                                    .update(cx, |c, cx| c.clear_after_send(window, cx));
                            });
                            this.chat_scroller
                                .update(cx, MessageScrollerState::scroll_to_end);
                        }
                    }
                    Err(error) => {
                        this.notice = Some(format!("Couldn't send message: {error}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn submit_rename(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        let title = self.rename_input.read(cx).value().trim().to_owned();
        if title.is_empty() {
            return;
        }
        self.thread_sheet = None;
        self.dispatch_with_notice(
            Op::Thread(ThreadOp::Rename { id, title }),
            "Couldn't rename thread",
            cx,
        );
        cx.notify();
    }

    fn confirm_delete_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        self.confirm_dialog = None;
        let Some(session) = self.session.clone() else {
            self.notice = Some("Not connected to host".into());
            cx.notify();
            return;
        };
        let deleting_active = self.model.active_thread_id() == Some(&id);
        let task = session.dispatch(
            Op::Thread(ThreadOp::Delete {
                id,
                approval_thread_id: None,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| match task.await {
            Ok(_) => {
                _ = this.update(cx, |this, cx| {
                    if deleting_active {
                        this.go_back(cx);
                    }
                    cx.notify();
                });
            }
            Err(error) => {
                _ = this.update(cx, |this, cx| {
                    this.notice = Some(format!("Couldn't delete thread: {error}"));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn render_host_pill(&self, cx: &mut Context<Self>) -> AnyElement {
        let (glyph, tint, status_word) = connection_status_badge(&self.model.connection, cx);
        let label = self.host_label();
        h_flex()
            .id("phone-header-host-pill")
            .min_h(px(TAP))
            .py(px(6.0))
            .items_center()
            .cursor_pointer()
            .ui_observe_as(Facts::button(format!("Host: {label}, {status_word}")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_root_tab(RootTab::Settings, cx);
            }))
            .child(
                h_flex()
                    .h(px(32.0))
                    .max_w(px(128.0))
                    .px(px(10.0))
                    .gap(px(5.0))
                    .items_center()
                    .rounded_full()
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.65))
                    .bg(cx.theme().muted)
                    .child(icon(glyph, 13.0, tint))
                    .child(
                        div()
                            .min_w_0()
                            .type_caption(cx)
                            .strong()
                            .ink(cx)
                            .ellipsis()
                            .child(label),
                    ),
            )
            .into_any_element()
    }

    fn render_new_thread_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let _ = self;
        h_flex()
            .id("phone-new-thread-btn")
            .size(px(TAP))
            .items_center()
            .justify_center()
            .cursor_pointer()
            .ui_observe_as(Facts::button("New thread"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_new_thread(window, cx);
            }))
            .child(
                h_flex()
                    .size(px(34.0))
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(cx.theme().action.opacity(0.14))
                    .child(icon(IconName::Plus, 18.0, cx.theme().action)),
            )
            .into_any_element()
    }

    fn render_header(&self, top: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let route = self.model.navigation.current().clone();
        let can_back = self.model.navigation.can_go_back();
        let title: SharedString = match &route {
            Route::Pair => "Connect".into(),
            Route::Threads => "Threads".into(),
            Route::Root(tab) => tab.label().into(),
            Route::NewThread => "New thread".into(),
            Route::Thread { id, .. } => self
                .model
                .thread(id)
                .map_or_else(|| "Thread".into(), |thread| thread.title.clone().into()),
        };
        let on_threads = matches!(route, Route::Threads | Route::Root(RootTab::Threads));
        let active_thread = match &route {
            Route::Thread { id, tab } => Some((id.clone(), *tab)),
            _ => None,
        };
        let on_chat = matches!(active_thread, Some((_, ThreadTab::Chat)));
        let connected = self.model.connection.is_connected();

        let find_action = on_chat.then(|| {
            let open = self.model.search_open;
            let (find_icon, find_label) = if open {
                (IconName::Close, "Close search")
            } else {
                (IconName::Search, "Find in thread")
            };
            icon_action("phone-chat-find", find_icon, find_label)
                .when(open, Button::selected)
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.model.search_open {
                        this.model.close_search();
                    } else {
                        this.model.open_search();
                        let focus = this.search_input.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    }
                    cx.notify();
                }))
        });

        let more_action = active_thread.map(|(thread_id, _)| {
            icon_action("phone-thread-more", IconName::Ellipsis, "Thread actions").on_click(
                cx.listener(move |this, _, _, cx| {
                    this.thread_sheet = Some(ThreadActionSheet::Menu {
                        id: thread_id.clone(),
                    });
                    cx.notify();
                }),
            )
        });

        let new_thread_action =
            (on_threads && connected).then(|| self.render_new_thread_button(cx));

        v_flex()
            .id("phone-header")
            .flex_none()
            .w_full()
            .pt(top)
            .bg(cx.theme().background)
            .hair_b(cx)
            .ui_container()
            .child(
                h_flex()
                    .w_full()
                    .h(px(HEADER))
                    .when(can_back, |bar| bar.pl(px(4.0)).pr(px(8.0)))
                    .when(!can_back, |bar| bar.pl(px(16.0)).pr(px(10.0)))
                    .gap(px(4.0))
                    .items_center()
                    .when(can_back, |bar| {
                        bar.child(
                            icon_action("phone-back", IconName::ChevronLeft, "Back").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.go_back(cx);
                                }),
                            ),
                        )
                    })
                    .child(
                        div()
                            .grow()
                            .ellipsis()
                            .when(!can_back, |el| {
                                el.text_size(px(22.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .ink(cx)
                            })
                            .when(can_back, |el| el.title_ink(cx))
                            .child(title),
                    )
                    .when(on_threads, |bar| bar.child(self.render_host_pill(cx)))
                    .when_some(new_thread_action, gpui::ParentElement::child)
                    .when_some(find_action, gpui::ParentElement::child)
                    .when_some(more_action, gpui::ParentElement::child),
            )
            .into_any_element()
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let route = self.model.navigation.current();
        if self.notice.is_none()
            && (matches!(route, Route::Pair | Route::Root(RootTab::Settings))
                || self.model.connection.is_connected()
                || (matches!(route, Route::Threads | Route::Root(RootTab::Threads))
                    && self.model.snapshot.threads.is_empty()))
        {
            return None;
        }
        let (fill, edge, mark, text, action) = if let Some(notice) = &self.notice {
            let danger = cx.theme().danger;
            (
                danger.opacity(0.14),
                danger.opacity(0.35),
                icon(IconName::CircleAlert, 16.0, danger).into_any_element(),
                notice.clone(),
                icon_action("phone-banner-close", IconName::Close, "Dismiss error").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }),
                ),
            )
        } else {
            let (glyph, text) = match &self.model.connection {
                ConnectionState::Disconnected => (None, "Not connected to a host".to_owned()),
                ConnectionState::Connecting => (Some(Tone::Busy), "Connecting to host…".to_owned()),
                ConnectionState::Reconnecting { reason } => {
                    (Some(Tone::Busy), format!("Reconnecting… {reason}"))
                }
                ConnectionState::Failed(reason) => (Some(Tone::Failed), reason.clone()),
                ConnectionState::Connected { .. } => return None,
            };
            let mark = glyph.map_or_else(
                || icon(IconName::CircleStop, 15.0, cx.theme().muted_foreground).into_any_element(),
                |tone| tone.mark(cx),
            );
            let action = if self.credentials.is_some() {
                icon_action("phone-banner-retry", IconName::RotateCw, "Retry connection")
                    .on_click(cx.listener(|this, _, _, cx| this.retry_connection(cx)))
            } else {
                icon_action("phone-banner-pair", IconName::ArrowRight, "Pair a host")
                    .on_click(cx.listener(|this, _, _, cx| this.open_pair(cx)))
            };
            (cx.theme().muted, cx.theme().border, mark, text, action)
        };
        Some(
            h_flex()
                .id("phone-banner")
                .flex_none()
                .w_full()
                .min_h(px(TAP))
                .items_center()
                .gap(px(8.0))
                .pl(px(16.0))
                .pr(px(4.0))
                .bg(fill)
                .border_b_1()
                .border_color(edge)
                .child(mark)
                .child(div().grow().type_caption(cx).line().ink(cx).child(text))
                .child(action)
                .into_any_element(),
        )
    }

    fn render_tab_bar(&self, bottom: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let active = self.model.active_root_tab().unwrap_or(RootTab::Threads);
        let pending = self.model.snapshot.pending_interactions.len()
            + self.model.snapshot.standalone_approvals.len();
        h_flex()
            .id("phone-tab-bar")
            .flex_none()
            .w_full()
            .gap(px(4.0))
            .px(px(12.0))
            .pt(px(8.0))
            .pb(bottom.max(px(22.0)))
            .bg(cx.theme().sidebar)
            .hair_t(cx)
            .children(
                [
                    (RootTab::Threads, IconName::MessagesSquare),
                    (RootTab::Approvals, IconName::ListChecks),
                    (RootTab::Settings, IconName::Settings),
                ]
                .into_iter()
                .map(|(tab, glyph)| {
                    let badge = (tab == RootTab::Approvals && pending > 0).then_some(pending);
                    let id = format!("phone-root-{}", tab.label());
                    root_tab(id, tab.label(), glyph, tab == active, badge, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.set_root_tab(tab, cx);
                        }),
                    )
                }),
            )
            .into_any_element()
    }

    fn render_current_body(
        &self,
        route: Route,
        dock_bottom: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match route {
            Route::Pair => pairing::render_pair(self, cx),
            Route::Threads | Route::Root(RootTab::Threads) => threads::render_threads(self, cx),
            Route::NewThread => new_thread::render_new_thread(self, dock_bottom, window, cx),
            Route::Root(RootTab::Approvals) => {
                let all: Vec<PendingInteraction> = self
                    .model
                    .snapshot
                    .pending_interactions
                    .iter()
                    .chain(self.model.snapshot.standalone_approvals.iter())
                    .cloned()
                    .collect();
                approvals::render_approvals(self, &all, true, cx)
            }
            Route::Root(RootTab::Settings) => settings::render_settings_tab(self, window, cx),
            Route::Thread { id, tab } => chat::render_thread(self, &id, tab, dock_bottom, cx),
        }
    }

    fn has_overlay(&self) -> bool {
        self.confirm_dialog.is_some()
            || self.thread_sheet.is_some()
            || self.new_thread_picker.is_some()
            || self.composer_sheet.is_some()
    }

    fn render_overlay(
        &self,
        safe_bottom: Pixels,
        ime_bottom: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(confirm) = &self.confirm_dialog {
            return Some(Self::render_confirm_overlay(
                confirm,
                safe_bottom,
                ime_bottom,
                cx,
            ));
        }
        if let Some(sheet) = &self.thread_sheet {
            return Some(self.render_thread_sheet_overlay(sheet, safe_bottom, ime_bottom, cx));
        }
        if let Some(picker) = self.new_thread_picker {
            let content = new_thread::render_new_thread_picker_sheet(self, picker, cx);
            return Some(
                sheet_backdrop(
                    "phone-new-picker-sheet",
                    safe_bottom,
                    ime_bottom,
                    content,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.new_thread_picker = None;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        if let Some(sheet) = &self.composer_sheet {
            let content = sheets::render_composer_sheet(self, sheet, window, cx);
            return Some(
                sheet_backdrop("phone-composer-sheet", safe_bottom, ime_bottom, content, cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.composer_sheet = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        None
    }

    fn render_thread_sheet_overlay(
        &self,
        sheet: &ThreadActionSheet,
        safe_bottom: Pixels,
        ime_bottom: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = match sheet {
            ThreadActionSheet::Menu { id } => self.render_thread_menu_sheet(id, cx),
            ThreadActionSheet::Rename { id } => self.render_rename_sheet(id, cx),
        };
        sheet_backdrop("phone-thread-sheet", safe_bottom, ime_bottom, content, cx)
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread_sheet = None;
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_thread_menu_sheet(&self, id: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let is_archived = self.model.is_thread_archived(id);
        let title = self
            .model
            .thread(id)
            .map_or_else(|| "Thread".to_owned(), |thread| thread.title.clone());
        let rename_id = id.clone();
        let archive_id = id.clone();
        let delete_id = id.clone();
        v_flex()
            .gap(px(10.0))
            .child(div().title_ink(cx).ellipsis().child(title))
            .child(
                Button::secondary("phone-sheet-rename", "Rename thread")
                    .icon(IconName::Pencil)
                    .fill()
                    .h(px(CTA))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let current = this
                            .model
                            .thread(&rename_id)
                            .map_or_else(String::new, |t| t.title.clone());
                        this.rename_input
                            .update(cx, |i, cx| i.set_value(current, window, cx));
                        this.thread_sheet = Some(ThreadActionSheet::Rename {
                            id: rename_id.clone(),
                        });
                        let focus = this.rename_input.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::secondary(
                    "phone-sheet-archive",
                    if is_archived {
                        "Unarchive thread"
                    } else {
                        "Archive thread"
                    },
                )
                .icon(IconName::Archive)
                .fill()
                .h(px(CTA))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.thread_sheet = None;
                    if is_archived {
                        this.unarchive_thread(archive_id.clone(), cx);
                    } else {
                        this.archive_thread(archive_id.clone(), cx);
                    }
                })),
            )
            .child(
                destructive_sheet_button(
                    "phone-sheet-delete",
                    IconName::Trash,
                    "Delete thread",
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.thread_sheet = None;
                    this.request_delete_thread(delete_id.clone(), cx);
                })),
            )
            .child(self.dismiss_thread_sheet_button("phone-sheet-cancel", cx))
            .into_any_element()
    }

    fn dismiss_thread_sheet_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        let _ = self;
        Button::secondary(id, "Cancel")
            .fill()
            .h(px(TAP))
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread_sheet = None;
                cx.notify();
            }))
    }

    fn render_rename_sheet(&self, id: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let save_id = id.clone();
        v_flex()
            .gap(px(12.0))
            .child(div().title_ink(cx).child("Rename thread"))
            .child(
                Input::new(&self.rename_input)
                    .large()
                    .body_ink(cx)
                    .aria_label("New thread title"),
            )
            .child(
                Button::primary("phone-rename-save", "Save")
                    .fill()
                    .h(px(CTA))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.submit_rename(save_id.clone(), cx);
                    })),
            )
            .child(self.dismiss_thread_sheet_button("phone-rename-cancel", cx))
            .into_any_element()
    }

    fn render_confirm_overlay(
        confirm: &ConfirmDialog,
        safe_bottom: Pixels,
        ime_bottom: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (heading, detail, action) = match confirm {
            ConfirmDialog::DeleteThread { id, title } => {
                let target = id.clone();
                (
                    "Delete thread?",
                    format!(
                        "“{title}” and its conversation history will be permanently removed from your host."
                    ),
                    destructive_sheet_button(
                        "phone-confirm-delete",
                        IconName::Trash,
                        "Delete thread",
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_delete_thread(target.clone(), cx);
                    }))
                    .into_any_element(),
                )
            }
            ConfirmDialog::ForgetHost { host_name } => (
                "Forget this host?",
                format!(
                    "Saved credentials for “{host_name}” will be removed. You'll need a new pairing link or QR code to reconnect."
                ),
                destructive_sheet_button(
                    "phone-confirm-forget",
                    IconName::Trash,
                    "Forget Host",
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.forget_host(window, cx);
                }))
                .into_any_element(),
            ),
        };
        let content = v_flex()
            .gap(px(12.0))
            .child(div().title_ink(cx).child(heading))
            .child(div().body_ink(cx).dim(cx).line().child(detail))
            .child(action)
            .child(
                Button::secondary("phone-confirm-cancel", "Cancel")
                    .fill()
                    .h(px(TAP))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_dialog = None;
                        cx.notify();
                    })),
            )
            .into_any_element();
        sheet_backdrop("phone-confirm-sheet", safe_bottom, ime_bottom, content, cx)
            .on_click(cx.listener(|this, _, _, cx| {
                this.confirm_dialog = None;
                cx.notify();
            }))
            .into_any_element()
    }

    fn sync_keyboard_scroll(
        &mut self,
        route: &Route,
        ime_bottom: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let grew = ime_bottom > self.last_ime_bottom;
        self.last_ime_bottom = ime_bottom;
        if !grew {
            return;
        }
        match route {
            Route::NewThread => {
                let title_focused = self
                    .new_title_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window);
                let prompt_focused = self
                    .new_prompt_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window);
                if title_focused || prompt_focused {
                    self.new_thread_scroll.scroll_to_bottom();
                }
            }
            Route::Pair => {
                let alias_focused = self
                    .alias_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window);
                let label_focused = self
                    .label_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window);
                if alias_focused || label_focused {
                    self.pair_scroll.scroll_to_bottom();
                }
            }
            Route::Thread {
                tab: ThreadTab::Chat,
                ..
            } if !self.chat_track.scrolled_up => {
                self.chat_scroller
                    .update(cx, MessageScrollerState::scroll_to_end);
            }
            _ => {}
        }
    }
}

impl PhoneHost for PhoneApp {
    fn model(&self) -> &PhoneModel {
        &self.model
    }
    fn session(&self) -> Option<&RemoteSession> {
        self.session.as_ref()
    }
    fn credentials(&self) -> Option<&DeviceCredentials> {
        self.credentials.as_ref()
    }
    fn pairing_status(&self) -> &PairingStatus {
        &self.pairing_status
    }
    fn approval_checking(&self) -> bool {
        self.approval_checking
    }
    fn uri_input(&self) -> &Entity<InputState> {
        &self.uri_input
    }
    fn alias_input(&self) -> &Entity<InputState> {
        &self.alias_input
    }
    fn label_input(&self) -> &Entity<InputState> {
        &self.label_input
    }
    fn search_input(&self) -> &Entity<InputState> {
        &self.search_input
    }
    fn threads_search_input(&self) -> &Entity<InputState> {
        &self.threads_search_input
    }
    fn new_title_input(&self) -> &Entity<InputState> {
        &self.new_title_input
    }
    fn new_prompt_input(&self) -> &Entity<TextareaState> {
        &self.new_prompt_input
    }
    fn file_filter_input(&self) -> &Entity<InputState> {
        &self.file_filter_input
    }
    fn file_filter_query(&self) -> &str {
        &self.file_filter_query
    }
    fn workspace_files(&self) -> &[String] {
        &self.workspace_files.files
    }
    fn loading_workspace_files(&self) -> bool {
        self.workspace_files.loading
    }
    fn uri_error(&self) -> Option<&str> {
        self.uri_error.as_deref()
    }
    fn label_error(&self) -> Option<&str> {
        self.label_error.as_deref()
    }
    fn pair_hint(&self) -> Option<&str> {
        self.pair_hint.as_deref()
    }
    fn pair_ready(&self) -> Option<&ReadyPair> {
        self.pair_ready.as_ref()
    }
    fn answering(&self) -> Option<&(PendingInteractionId, String)> {
        self.answering.as_ref()
    }
    fn approval_errors(&self) -> &BTreeMap<PendingInteractionId, String> {
        &self.approval_errors
    }
    fn answered_approvals(&self) -> &BTreeMap<PendingInteractionId, String> {
        &self.answered_approvals
    }
    fn copied_code_block(&self) -> Option<&str> {
        self.copied_code_block.as_deref()
    }
    fn chat_scrolled_up(&self) -> bool {
        self.chat_track.scrolled_up
    }
    fn pair_scroll(&self) -> &ScrollHandle {
        &self.pair_scroll
    }
    fn new_thread_scroll(&self) -> &ScrollHandle {
        &self.new_thread_scroll
    }
    fn settings_scroll(&self) -> &ScrollHandle {
        &self.settings_scroll
    }
    fn threads_list_state(&self) -> &ListState {
        &self.threads_list_state
    }
    fn chat_scroller(&self) -> &Entity<MessageScrollerState> {
        &self.chat_scroller
    }
    fn composer(&self) -> &Entity<ChatComposerView> {
        &self.composer
    }
    fn swipe_state(&self) -> &SwipeActions {
        &self.swipe_state
    }
    fn diff_state(&self) -> &DiffViewState {
        &self.diff_state
    }
    fn new_thread_draft(&self) -> &NewThreadDraft {
        &self.new_thread_draft
    }
    fn host_label(&self) -> String {
        if let Some(creds) = self
            .credentials
            .as_ref()
            .or_else(|| self.session.as_ref().map(RemoteSession::credentials))
        {
            return creds.host_display_name();
        }
        match &self.model.connection {
            ConnectionState::Connected { host_id } => short_host_id(host_id),
            _ => "Not connected".into(),
        }
    }

    fn open_thread(&mut self, id: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        self.unwatch_active();
        self.swipe_state.close();
        self.thread_sheet = None;
        self.composer_sheet = None;
        self.confirm_dialog = None;
        self.queued_mode = None;
        self.loading_older_for = None;
        self.workspace_files = WorkspaceFilesState::default();
        self.notice = None;
        self.answering = None;
        self.diff_state.reset_for_thread(id.clone());
        self.model.open_thread(id.clone());
        let draft = self.model.draft(&id).to_owned();
        self.composer
            .update(cx, |composer, cx| composer.set_draft(draft, window, cx));
        self.sync_chat_scroller(&id, None, cx);
        self.chat_scroller
            .update(cx, MessageScrollerState::scroll_to_end);
        let Some(session) = self.session.clone() else {
            cx.notify();
            return;
        };
        session.watch_thread(&id);
        let is_terminal = self
            .model
            .thread(&id)
            .is_some_and(|thread| thread.link == Link::Terminal);
        if is_terminal {
            session.watch_terminal(&id, None, cx);
        }
        self.watched_thread = Some((id.clone(), is_terminal));
        Self::fetch_thread_tail(&session, id, cx);
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.confirm_dialog.take().is_some()
            || self.thread_sheet.take().is_some()
            || self.new_thread_picker.take().is_some()
            || self.composer_sheet.take().is_some()
        {
            cx.notify();
            return;
        }
        let was_thread = self.model.active_thread_id().cloned();
        if self.model.go_back() {
            if was_thread.is_some() && self.model.active_thread_id() != was_thread.as_ref() {
                self.unwatch_active();
            }
            self.back_swipe.reset();
            self.sync_threads_list(false);
            cx.notify();
        }
    }

    fn open_new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.swipe_state.close();
        self.new_thread_picker = None;
        let default_project = self
            .model
            .sorted_projects()
            .first()
            .map(|project| project.id.clone());
        self.new_thread_draft = NewThreadDraft {
            project_id: default_project.clone(),
            ..NewThreadDraft::default()
        };
        self.new_title_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.new_prompt_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.new_thread_scroll.set_offset(Point::default());
        self.model.navigation.push(Route::NewThread);
        self.load_programs_for_new_thread(default_project, cx);
        cx.notify();
    }

    fn start_new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_thread_draft.submitting {
            return;
        }
        let Some(project_id) = self.new_thread_draft.project_id.clone().or_else(|| {
            self.model
                .sorted_projects()
                .first()
                .map(|project| project.id.clone())
        }) else {
            self.new_thread_draft.error = Some("Select a project first.".into());
            cx.notify();
            return;
        };
        let Some(session) = self.session.clone() else {
            self.new_thread_draft.error = Some("Not connected to host.".into());
            cx.notify();
            return;
        };
        let title_raw = self.new_title_input.read(cx).value().trim().to_owned();
        let title = (!title_raw.is_empty()).then_some(title_raw);
        let prompt_raw = self.new_prompt_input.read(cx).value().trim().to_owned();
        let prompt = (self.new_thread_draft.link == Link::Acp && !prompt_raw.is_empty())
            .then_some(prompt_raw);
        let run = Run {
            project_id,
            program: self.new_thread_draft.program.clone(),
            link: self.new_thread_draft.link,
            title,
            environment: EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt,
            prompt_file: None,
            metadata: None,
        };
        self.new_thread_draft.submitting = true;
        self.new_thread_draft.error = None;
        let task = session.dispatch(Op::Thread(ThreadOp::Run(Box::new(run))), cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| {
                this.new_thread_draft.submitting = false;
                match result {
                    Ok(OpResult::Thread(thread)) => {
                        if let Some(session) = &this.session {
                            this.model.apply_snapshot(session.snapshot());
                            this.sync_threads_list(false);
                        }
                        if matches!(this.model.navigation.current(), Route::NewThread) {
                            this.model.navigation.pop();
                        }
                        this.open_thread(thread.id, window, cx);
                    }
                    Ok(_) => {
                        this.new_thread_draft.error = Some("Unexpected response from host.".into());
                    }
                    Err(error) => {
                        this.new_thread_draft.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_new_thread_picker(&mut self, picker: NewThreadPickerSheet, cx: &mut Context<Self>) {
        self.new_thread_picker = Some(picker);
        cx.notify();
    }

    fn select_new_thread_project(&mut self, id: ProjectId, cx: &mut Context<Self>) {
        self.new_thread_draft.project_id = Some(id.clone());
        self.new_thread_picker = None;
        self.load_programs_for_new_thread(Some(id), cx);
    }

    fn select_new_thread_program(&mut self, command: String, acp: bool, cx: &mut Context<Self>) {
        self.new_thread_draft.program = command;
        self.new_thread_draft.link = if acp { Link::Acp } else { Link::Terminal };
        self.new_thread_picker = None;
        cx.notify();
    }

    fn select_new_thread_link(&mut self, link: Link, cx: &mut Context<Self>) {
        self.new_thread_draft.link = link;
        cx.notify();
    }

    fn open_pair(&mut self, cx: &mut Context<Self>) {
        self.unwatch_active();
        self.pair_scroll.set_offset(Point::default());
        self.model.navigation.push(Route::Pair);
        cx.notify();
    }

    fn start_qr_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pair_hint = None;
        let (tx, rx) = async_channel::bounded::<QrScanResult>(1);
        present_qr_scanner(move |result| {
            let _ = tx.try_send(result);
        });
        self.qr_scan_task = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok(result) = rx.recv().await {
                _ = this.update_in(cx, |this, window, cx| {
                    this.handle_qr_scan_result(result, window, cx);
                });
            }
        }));
    }

    fn paste_pairing_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sync_raw = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .or_else(read_ios_clipboard_text);
        if let Some(text) = normalize_paste(sync_raw.as_deref()) {
            self.apply_pairing_link(&text, window, cx);
            return;
        }
        let read_async = cx.read_from_clipboard_async();
        cx.spawn_in(window, async move |this, cx| {
            let async_text = read_async.await.ok().flatten().and_then(|item| item.text());
            _ = this.update_in(cx, |this, window, cx| {
                if let Some(text) = normalize_paste(async_text.as_deref()) {
                    this.apply_pairing_link(&text, window, cx);
                } else if ios_clipboard_has_content() {
                    let focus = this.uri_input.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                    this.pair_hint = Some(
                        "iOS blocked Paste — tap the Pairing link field to paste, or allow Paste in Settings → Kagan."
                            .into(),
                    );
                    cx.notify();
                } else {
                    this.pair_hint = Some("Clipboard is empty".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn clear_uri_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.uri_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.uri_error = None;
        self.pair_hint = None;
        self.pair_ready = None;
        cx.notify();
    }

    fn start_pairing(&mut self, cx: &mut Context<Self>) {
        let raw_uri = self.uri_input.read(cx).value().to_string();
        let raw_label = self.label_input.read(cx).value().to_string();
        let raw_alias = self.alias_input.read(cx).value().to_string();
        self.uri_error = None;
        self.label_error = None;
        self.pair_hint = None;
        self.pair_ready = None;
        let request = match PairingRequest::parse(&raw_uri, &raw_label) {
            Ok(request) => request.with_alias(&raw_alias),
            Err(error) => {
                match error.field() {
                    PairingField::Uri => self.uri_error = Some(error.to_string()),
                    PairingField::Label => self.label_error = Some(error.to_string()),
                }
                cx.notify();
                return;
            }
        };
        self.approval_task = None;
        self.approval_checking = false;
        self.notice = None;
        self.pairing_status = PairingStatus::Redeeming;
        cx.spawn(async move |this, cx| {
            let result = RemoteSession::pair(request).await;
            _ = this.update(cx, |this, cx| match result {
                Ok((outcome, credentials)) => {
                    let status = if scope_awaits_approval(Some(outcome.scope)) {
                        PairingStatus::awaiting_approval(&credentials)
                    } else {
                        PairingStatus::Paired(outcome)
                    };
                    this.save_credentials_to_keychain(&credentials, cx);
                    this.credentials = Some(credentials);
                    this.pairing_status = status;
                    this.drive_pairing_connect(cx);
                    cx.notify();
                }
                Err(error) => {
                    this.pairing_status = PairingStatus::Failed(friendly_error(&error));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn check_approval_now(&mut self, cx: &mut Context<Self>) {
        if !self.pairing_status.is_awaiting_approval() || self.approval_checking {
            return;
        }
        self.pairing_status.set_unreachable(None);
        self.drive_pairing_connect(cx);
        cx.notify();
    }

    fn cancel_awaiting_approval(&mut self, cx: &mut Context<Self>) {
        self.approval_task = None;
        self.approval_checking = false;
        self.clear_credentials_from_keychain(cx);
        self.credentials = None;
        self.model.connection = ConnectionState::Disconnected;
        self.pairing_status.cancel();
        self.notice = None;
        cx.notify();
    }

    fn retry_connection(&mut self, cx: &mut Context<Self>) {
        if let Some(credentials) = self.credentials.clone() {
            self.connect_credentials(credentials, cx);
        } else {
            self.open_pair(cx);
        }
    }

    fn request_forget_host(&mut self, cx: &mut Context<Self>) {
        self.confirm_dialog = Some(ConfirmDialog::ForgetHost {
            host_name: self.host_label(),
        });
        cx.notify();
    }

    fn select_theme(
        &mut self,
        id: PhoneThemeId,
        choice: ThemeChoice,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.model.set_theme(id, choice);
        if let Some(source) = &self.theme_source {
            source.apply(id, choice.resolve(ThemeMode::from(window.appearance())), cx);
        }
        cx.notify();
    }

    fn toggle_hide_empty_projects(&mut self, cx: &mut Context<Self>) {
        let next = self.model.toggle_hide_empty_projects();
        self.sync_threads_list(false);
        if let Some(session) = self.session.clone() {
            session
                .dispatch(
                    Op::Preference(PreferenceOp::Set {
                        key: SIDEBAR_HIDE_EMPTY_PROJECTS.to_owned(),
                        value: serde_json::Value::Bool(next),
                    }),
                    cx,
                )
                .detach();
        }
        cx.notify();
    }

    fn toggle_internal_archived(&mut self, cx: &mut Context<Self>) {
        let _ = self.model.toggle_internal_archived();
        self.sync_threads_list(false);
        cx.notify();
    }

    fn set_thread_filter(&mut self, filter: ThreadFilter, cx: &mut Context<Self>) {
        self.swipe_state.close();
        self.model.set_thread_filter(filter);
        self.sync_threads_list(true);
        cx.notify();
    }

    fn clear_threads_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.threads_search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.model.set_threads_search_query(String::new());
        self.sync_threads_list(true);
        cx.notify();
    }

    fn toggle_project(&mut self, id: ProjectId, cx: &mut Context<Self>) {
        self.swipe_state.close();
        self.model.toggle_project(id);
        self.sync_threads_list(false);
        cx.notify();
    }

    fn swipe_row_scroll(
        &mut self,
        id: ThreadId,
        dx: f32,
        dy: f32,
        phase: TouchPhase,
        cx: &mut Context<Self>,
    ) -> bool {
        let handled = self
            .swipe_state
            .handle_horizontal_scroll(&id, dx, dy, phase);
        if handled {
            cx.notify();
        }
        handled
    }

    fn close_swipe_row(&mut self, cx: &mut Context<Self>) {
        if self.swipe_state.close() {
            cx.notify();
        }
    }

    fn archive_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        self.dispatch_with_notice(
            Op::Thread(ThreadOp::Archive { id }),
            "Couldn't archive thread",
            cx,
        );
    }

    fn unarchive_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        self.dispatch_with_notice(
            Op::Thread(ThreadOp::Unarchive { id }),
            "Couldn't unarchive thread",
            cx,
        );
    }

    fn start_thread_again(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        self.dispatch_with_notice(
            Op::Thread(ThreadOp::StartAgain { id }),
            "Couldn't start thread again",
            cx,
        );
    }

    fn request_delete_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        let title = self
            .model
            .thread(&id)
            .map_or_else(|| "this thread".to_owned(), |thread| thread.title.clone());
        self.confirm_dialog = Some(ConfirmDialog::DeleteThread { id, title });
        cx.notify();
    }

    fn set_thread_tab(&mut self, tab: ThreadTab, cx: &mut Context<Self>) {
        if self.model.navigation.set_thread_tab(tab) {
            if tab == ThreadTab::Changes
                && let Some(id) = self.model.active_thread_id().cloned()
            {
                let scope = self.diff_state.scope;
                self.load_diffs(id, scope, cx);
            }
            cx.notify();
        }
    }

    fn set_diff_scope(&mut self, scope: DiffScope, cx: &mut Context<Self>) {
        if let Some(id) = self.model.active_thread_id().cloned() {
            self.load_diffs(id, scope, cx);
        }
    }

    fn toggle_diff_wrap(&mut self, cx: &mut Context<Self>) {
        self.diff_state.wrap_lines = !self.diff_state.wrap_lines;
        cx.notify();
    }

    fn select_diff_file(&mut self, path: String, cx: &mut Context<Self>) {
        if self.diff_state.selected_path.as_deref() == Some(path.as_str()) {
            self.diff_state.selected_path = None;
            self.diff_state.file_view = None;
            self.diff_state.file_error = None;
            cx.notify();
            return;
        }
        let Some(id) = self.model.active_thread_id().cloned() else {
            return;
        };
        let scope = self.diff_state.scope;
        self.diff_state.selected_path = Some(path.clone());
        self.diff_state.loading_file = true;
        self.diff_state.file_view = None;
        self.diff_state.file_error = None;
        let Some(session) = self.session.clone() else {
            self.diff_state.loading_file = false;
            self.diff_state.file_error = Some("Not connected to host".into());
            cx.notify();
            return;
        };
        let task = session.dispatch(
            Op::Diff(DiffOp::Show {
                query: DiffQuery::new(id.clone(), scope),
                path: path.clone(),
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                if this.diff_state.thread_id.as_ref() != Some(&id)
                    || this.diff_state.scope != scope
                    || this.diff_state.selected_path.as_deref() != Some(path.as_str())
                {
                    return;
                }
                this.diff_state.loading_file = false;
                match result {
                    Ok(OpResult::DiffFile(view)) => {
                        this.diff_state.file_view = Some(view);
                        this.diff_state.file_error = None;
                    }
                    Ok(_) => {
                        this.diff_state.file_error = Some("Unexpected diff response".into());
                    }
                    Err(error) => {
                        this.diff_state.file_error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh_diffs(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.model.active_thread_id().cloned() {
            let scope = self.diff_state.scope;
            self.load_diffs(id, scope, cx);
        }
    }

    fn clear_chat_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let _ = self.model.set_search_query(String::new());
        cx.notify();
    }

    fn step_chat_search(&mut self, step: Step, cx: &mut Context<Self>) {
        let _ = self.model.step_search(step);
        self.scroll_to_active_match(cx);
        cx.notify();
    }

    fn scroll_chat_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.chat_track.scrolled_up = false;
        self.chat_scroller
            .update(cx, MessageScrollerState::scroll_to_end);
        cx.notify();
    }

    fn toggle_chat_row(&mut self, row_id: u64, row_index: usize, cx: &mut Context<Self>) {
        self.model.toggle_row(row_id);
        self.chat_scroller.update(cx, |scroller, cx| {
            let _ = scroller.remeasure_items(row_index..row_index + 1, cx);
        });
        cx.notify();
    }

    fn mark_code_copied(&mut self, key: String, cx: &mut Context<Self>) {
        self.copied_code_block = Some(key.clone());
        self.copied_code_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            _ = this.update(cx, |this, cx| {
                if this.copied_code_block.as_deref() == Some(key.as_str()) {
                    this.copied_code_block = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn unqueue_message(&mut self, id: ThreadId, message: u64, cx: &mut Context<Self>) {
        self.dispatch_with_notice(
            Op::Thread(ThreadOp::Unqueue { id, message }),
            "Couldn't remove queued message",
            cx,
        );
    }

    fn steer_queued_message(&mut self, id: ThreadId, message: u64, cx: &mut Context<Self>) {
        self.dispatch_with_notice(
            Op::Thread(ThreadOp::Steer {
                id,
                text: None,
                message: Some(message),
                attachments: Vec::new(),
            }),
            "Couldn't steer message",
            cx,
        );
    }

    fn send_soft_key(&mut self, id: ThreadId, key: SoftKey, cx: &mut Context<Self>) {
        let Some(bytes) = self.model.handle_soft_key(key, false) else {
            cx.notify();
            return;
        };
        let Some(session) = self.session.clone() else {
            cx.notify();
            return;
        };
        let op = ThreadOp::Input {
            id,
            terminal: None,
            text: bytes,
            attachments: Vec::new(),
        };
        session.dispatch(Op::Thread(op), cx).detach();
        cx.notify();
    }

    fn answer_approval(
        &mut self,
        thread_id: Option<ThreadId>,
        interaction_id: PendingInteractionId,
        option_id: String,
        option_label: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            self.approval_errors
                .insert(interaction_id, "Not connected to host".into());
            cx.notify();
            return;
        };
        self.approval_errors.remove(&interaction_id);
        self.answering = Some((interaction_id.clone(), option_id.clone()));
        let id_for_result = interaction_id.clone();
        let task = session.answer(thread_id, interaction_id, option_id, cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                this.answering = None;
                match result {
                    Ok(_) => {
                        this.approval_errors.remove(&id_for_result);
                        this.answered_approvals.insert(id_for_result, option_label);
                    }
                    Err(error) => {
                        this.approval_errors
                            .insert(id_for_result, error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn pick_mode_option(
        &mut self,
        option: String,
        value: String,
        name: String,
        risky: bool,
        cx: &mut Context<Self>,
    ) {
        let working = self
            .model
            .active_thread_id()
            .is_some_and(|id| self.model.is_thread_working(id));
        if risky || working {
            self.composer_sheet = Some(ComposerSheet::Mode {
                pending: Some(PendingModeConfirm {
                    option,
                    value,
                    name,
                    risky,
                }),
            });
            cx.notify();
        } else {
            self.apply_thread_option(option, value, cx);
        }
    }

    fn apply_thread_option(&mut self, option: String, value: String, cx: &mut Context<Self>) {
        self.composer_sheet = None;
        self.queued_mode = None;
        let Some(id) = self.model.active_thread_id().cloned() else {
            cx.notify();
            return;
        };
        self.dispatch_with_notice(
            Op::Thread(ThreadOp::Option { id, option, value }),
            "Couldn't update option",
            cx,
        );
        cx.notify();
    }

    fn queue_mode_switch(
        &mut self,
        option: String,
        value: String,
        name: String,
        risky: bool,
        cx: &mut Context<Self>,
    ) {
        self.composer_sheet = None;
        self.queued_mode = Some(QueuedModeSwitch {
            option,
            value,
            name,
            risky,
        });
        cx.notify();
    }

    fn open_workspace_files_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_filter_query.clear();
        self.file_filter_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.composer_sheet = Some(ComposerSheet::WorkspaceFiles);
        if let Some(id) = self.model.active_thread_id().cloned() {
            self.fetch_workspace_files(id, cx);
        }
        cx.notify();
    }

    fn pick_photo_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_sheet = None;
        let (tx, rx) = async_channel::bounded::<MediaPickResult>(1);
        present_photo_picker(move |result| {
            let _ = tx.try_send(result);
        });
        self.media_pick_task = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok(result) = rx.recv().await {
                _ = this.update(cx, |this, cx| match result {
                    MediaPickResult::Picked(attachment) => {
                        this.stage_attachment(attachment, cx);
                    }
                    MediaPickResult::Cancelled => {}
                    MediaPickResult::Unavailable(msg) => {
                        this.notice = Some(msg);
                        cx.notify();
                    }
                });
            }
        }));
        cx.notify();
    }

    fn stage_attachment(&mut self, attachment: Attachment, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| {
            composer.stage_attachment(attachment, cx);
        });
    }

    fn close_composer_sheet(&mut self, cx: &mut Context<Self>) {
        self.composer_sheet = None;
        cx.notify();
    }

    fn set_root_tab(&mut self, tab: RootTab, cx: &mut Context<Self>) {
        self.unwatch_active();
        self.swipe_state.close();
        self.thread_sheet = None;
        self.new_thread_picker = None;
        self.composer_sheet = None;
        self.confirm_dialog = None;
        if tab == RootTab::Settings {
            self.settings_scroll.set_offset(Point::default());
        }
        self.model.navigation.replace_root(Route::Root(tab));
        self.sync_threads_list(false);
        cx.notify();
    }
}

impl Render for PhoneApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let insets = window.insets();
        let top = insets.safe_area.top;
        let ime_bottom = insets.ime.bottom;
        let safe_bottom = insets.safe_area.bottom;
        let ime_open = ime_bottom > px(0.0);
        let dock_bottom = if ime_open {
            ime_bottom + px(10.0)
        } else {
            safe_bottom.max(px(26.0)) + px(8.0)
        };
        let current_route = self.model.navigation.current().clone();
        self.sync_keyboard_scroll(&current_route, ime_bottom, window, cx);
        if matches!(
            current_route,
            Route::Thread {
                tab: ThreadTab::Chat,
                ..
            }
        ) {
            self.sync_composer(dock_bottom, cx);
        }
        let show_tabs = self.model.active_root_tab().is_some() && !ime_open;
        let banner = self.render_banner(cx);
        let owns_bottom = matches!(current_route, Route::Thread { .. } | Route::NewThread);
        let body = self.render_current_body(current_route, dock_bottom, window, cx);
        let overlay = self.render_overlay(safe_bottom, ime_bottom, window, cx);
        let back_offset = self.back_swipe.progress().unwrap_or(0.0) * 96.0;

        div()
            .id("phone-root")
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .ink(cx)
            .on_back_gesture(cx.listener(|this, event: &BackGestureEvent, window, cx| {
                let can_back = this.model.navigation.can_go_back() && !this.has_overlay();
                match this.back_swipe.handle_back_gesture(event, can_back) {
                    BackSwipeOutcome::Claimed => {
                        window.prevent_default();
                        cx.notify();
                    }
                    BackSwipeOutcome::Updated | BackSwipeOutcome::Cancelled => {
                        cx.notify();
                    }
                    BackSwipeOutcome::Committed => {
                        this.go_back(cx);
                    }
                    BackSwipeOutcome::Ignored => {}
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let can_back = this.model.navigation.can_go_back() && !this.has_overlay();
                let delta = event.delta.pixel_delta(window.line_height());
                let outcome = this.back_swipe.handle_edge_scroll(
                    f32::from(event.position.x),
                    f32::from(delta.x),
                    f32::from(delta.y),
                    event.touch_phase,
                    can_back,
                );
                match outcome {
                    BackSwipeOutcome::Claimed | BackSwipeOutcome::Updated => {
                        cx.stop_propagation();
                        cx.notify();
                    }
                    BackSwipeOutcome::Committed => {
                        cx.stop_propagation();
                        this.go_back(cx);
                    }
                    BackSwipeOutcome::Cancelled => {
                        cx.notify();
                    }
                    BackSwipeOutcome::Ignored => {}
                }
            }))
            .child(
                v_flex()
                    .size_full()
                    .when(back_offset > 0.5, |page| {
                        page.ml(px(back_offset))
                            .border_l_1()
                            .border_color(cx.theme().border)
                    })
                    .child(self.render_header(top, cx))
                    .when_some(banner, gpui::ParentElement::child)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .when(!show_tabs && !owns_bottom, |body| {
                                body.pb(if ime_open { ime_bottom } else { dock_bottom })
                            })
                            .child(body),
                    )
                    .when(show_tabs, |root| {
                        root.child(self.render_tab_bar(safe_bottom, cx))
                    }),
            )
            .when_some(overlay, gpui::ParentElement::child)
    }
}

fn extract_latest_options(result: Option<OpResult>) -> Option<(u64, Vec<ThreadOption>)> {
    let Some(OpResult::Events(events)) = result else {
        return None;
    };
    events
        .into_iter()
        .find_map(|event: Event| match event.kind {
            EventKind::Options { options } => Some((event.seq, options)),
            _ => None,
        })
}

fn extract_latest_commands(result: Option<OpResult>) -> Option<(u64, Vec<ThreadCommand>)> {
    let Some(OpResult::Events(events)) = result else {
        return None;
    };
    events
        .into_iter()
        .find_map(|event: Event| match event.kind {
            EventKind::Commands { commands } => Some((event.seq, commands)),
            _ => None,
        })
}

fn root_tab(
    id: String,
    label: &'static str,
    glyph: IconName,
    active: bool,
    badge: Option<usize>,
    cx: &App,
) -> Observed<Stateful<gpui::Div>> {
    let accessible = badge.map_or_else(
        || label.to_owned(),
        |count| format!("{label}, {count} pending"),
    );
    let ink = if active {
        cx.theme().action
    } else {
        cx.theme().muted_foreground
    };
    v_flex()
        .id(ElementId::Name(id.into()))
        .flex_1()
        .min_h(px(50.0))
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .cursor_pointer()
        .ui_observe_as(tab_facts(accessible, active))
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, 22.0, ink))
                .when_some(badge, |box_el, count| {
                    box_el.child(
                        div()
                            .absolute()
                            .top(px(-5.0))
                            .right(px(-12.0))
                            .child(badge_mark(count, cx)),
                    )
                }),
        )
        .child(
            div()
                .type_caption(cx)
                .when(active, PhoneExt::strong)
                .text_color(ink)
                .child(label),
        )
}

fn destructive_sheet_button(
    id: &'static str,
    glyph: IconName,
    label: &'static str,
    cx: &App,
) -> Observed<Stateful<gpui::Div>> {
    let danger = cx.theme().danger;
    h_flex()
        .id(id)
        .w_full()
        .h(px(CTA))
        .px(px(16.0))
        .gap(px(8.0))
        .items_center()
        .justify_center()
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(danger.opacity(0.5))
        .bg(danger.opacity(0.16))
        .cursor_pointer()
        .ui_observe_as(Facts::button(label))
        .child(icon(glyph, 16.0, danger))
        .child(div().type_body(cx).strong().text_color(danger).child(label))
}

fn sheet_backdrop(
    id: &'static str,
    safe_bottom: Pixels,
    ime_bottom: Pixels,
    content: AnyElement,
    cx: &App,
) -> Stateful<gpui::Div> {
    let sheet_bottom_pad = if ime_bottom > px(0.0) {
        ime_bottom + px(12.0)
    } else {
        safe_bottom.max(px(24.0)) + px(12.0)
    };
    v_flex()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .justify_end()
        .bg(cx.theme().overlay)
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .id(ElementId::Name(format!("{id}-card").into()))
                .flex_none()
                .w_full()
                .px(px(20.0))
                .pt(px(10.0))
                .pb(sheet_bottom_pad)
                .rounded_t(px(24.0))
                .border_t_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(
                    h_flex().w_full().pb(px(14.0)).justify_center().child(
                        div()
                            .w(px(36.0))
                            .h(px(5.0))
                            .rounded_full()
                            .bg(cx.theme().border),
                    ),
                )
                .child(content),
        )
}
