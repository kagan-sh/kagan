use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, ElementId, Entity, Focusable as _,
    Font, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, Styled,
    Subscription, Task, Window, canvas, div, px, relative,
};
use kg_client::ClientEvent;
use kg_domain::{
    Link, Op, OpResult, OptionRole, Order, PendingInteraction, PendingInteractionId, Role,
    ThreadId, ThreadIndicator, ThreadOp, Timestamp, ToolStatus,
};
use kg_kit::component::input::{Input, InputEvent, InputState};
use kg_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, ThemeMode, h_flex, v_flex,
};
use kg_ui_shared::approval::{CardStyle, Fill, answers, card_chrome};
use kg_ui_shared::brand::ringed_mark;
use kg_ui_shared::chat::part::model::{Row as ChatRow, RowKind, ToolRow};
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::chat::search::status_text;
use kg_ui_shared::client::UiClient as _;
use kg_ui_shared::design::{Button, Segment, Segmented, radius};
use kg_ui_shared::terminal::render::{GridRenderer, TerminalPaint};
use kg_ui_shared::terminal::soft_keys::SoftKey;
use kg_ui_shared::terminal::{cell_size_from, dimensions};
use kg_ui_shared::theme::{Tone, TypeScale as _, added, token_color, type_mono};
use kg_ui_shared::thread_list::view::indicator_tone;
use kg_ui_shared::thread_list::{Kind as ListKind, Row as ListRow};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::{Facts, Observed};

use crate::client::{
    ConnectionState, RemoteSession, friendly_error, is_awaiting_approval_error,
    scope_awaits_approval, unreachable_host_message,
};
use crate::navigation::{RootTab, Route, ThreadTab};
use crate::pairing::{
    DeviceCredentials, PairingField, PairingLinkOutcome, PairingRequest, PairingStatus, ReadyPair,
    approval_poll_delay, evaluate_pairing_link, extract_pairing_url, short_device_id,
    short_host_id, verification_code,
};
use crate::scanner::{QrScanResult, present_qr_scanner};
use crate::state::{PhoneModel, ThreadFilter};
use crate::theme::{PhoneThemeId, PhoneThemeSource, ThemeChoice};

const TAP: f32 = 44.0;
const CTA: f32 = 48.0;
const HEADER: f32 = 52.0;

trait PhoneExt: Styled + Sized {
    fn grow(self) -> Self {
        self.flex_1().min_w_0()
    }
    fn ellipsis(self) -> Self {
        self.overflow_hidden().text_ellipsis().whitespace_nowrap()
    }
    fn ink(self, cx: &App) -> Self {
        self.text_color(cx.theme().foreground)
    }
    fn dim(self, cx: &App) -> Self {
        self.text_color(cx.theme().muted_foreground)
    }
    fn body_ink(self, cx: &App) -> Self {
        self.type_body(cx).text_color(cx.theme().foreground)
    }
    fn cap_dim(self, cx: &App) -> Self {
        self.type_caption(cx)
            .text_color(cx.theme().muted_foreground)
    }
    fn title_ink(self, cx: &App) -> Self {
        self.type_title(cx)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(cx.theme().foreground)
    }
    fn strong(self) -> Self {
        self.font_weight(FontWeight::SEMIBOLD)
    }
    fn line(self) -> Self {
        self.line_height(relative(1.45))
    }
    fn hair_b(self, cx: &App) -> Self {
        self.border_b_1().border_color(cx.theme().border)
    }
    fn hair_t(self, cx: &App) -> Self {
        self.border_t_1().border_color(cx.theme().border)
    }
    fn panel(self, cx: &App) -> Self {
        self.rounded(px(radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
    }
    fn tap(self) -> Self {
        self.min_h(px(TAP)).cursor_pointer()
    }
}
impl PhoneExt for Div {}
impl PhoneExt for Stateful<Div> {}
impl PhoneExt for Input {}

pub struct PhoneApp {
    model: PhoneModel,
    theme_source: Option<PhoneThemeSource>,
    session: Option<RemoteSession>,
    credentials: Option<DeviceCredentials>,
    pairing_status: PairingStatus,
    approval_task: Option<Task<()>>,
    approval_checking: bool,
    uri_input: Entity<InputState>,
    alias_input: Entity<InputState>,
    label_input: Entity<InputState>,
    prompt_input: Entity<InputState>,
    search_input: Entity<InputState>,
    uri_error: Option<String>,
    label_error: Option<String>,
    pair_hint: Option<String>,
    pair_ready: Option<ReadyPair>,
    notice: Option<String>,
    answering: Option<(PendingInteractionId, String)>,
    approval_errors: BTreeMap<PendingInteractionId, String>,
    answered_approvals: BTreeMap<PendingInteractionId, String>,
    prompt_empty: bool,
    sending_prompt: bool,
    events_task: Option<Task<()>>,
    open_urls_task: Option<Task<()>>,
    qr_scan_task: Option<Task<()>>,
    page_scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
    _uri_sub: Subscription,
    _label_sub: Subscription,
    _search_sub: Subscription,
    _prompt_sub: Subscription,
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

    #[must_use]
    pub fn with_theme(
        initial: Option<DeviceCredentials>,
        theme_source: Option<PhoneThemeSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let uri_input = cx.new(|cx| InputState::new(window, cx).placeholder("kagan://pair?..."));
        let alias_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Optional, e.g. Work Mac"));
        let label_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("iPhone");
            input.set_value("iPhone", window, cx);
            input
        });
        let prompt_input = cx.new(|cx| InputState::new(window, cx).placeholder("Message…"));
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in thread"));
        let uri_sub = cx.subscribe_in(&uri_input, window, |this, _, event, _, cx| {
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
        let label_sub = cx.subscribe_in(&label_input, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.label_error = None;
                cx.notify();
            }
        });
        let search_sub = Self::subscribe_search(&search_input, window, cx);
        let prompt_sub = Self::subscribe_prompt(&prompt_input, window, cx);
        let mut app = Self {
            model: PhoneModel::new(),
            theme_source,
            session: None,
            credentials: None,
            pairing_status: PairingStatus::Idle,
            approval_task: None,
            approval_checking: false,
            uri_input,
            alias_input,
            label_input,
            prompt_input,
            search_input,
            uri_error: None,
            label_error: None,
            pair_hint: None,
            pair_ready: None,
            notice: None,
            answering: None,
            approval_errors: BTreeMap::new(),
            answered_approvals: BTreeMap::new(),
            prompt_empty: true,
            sending_prompt: false,
            events_task: None,
            open_urls_task: None,
            qr_scan_task: None,
            page_scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            chat_scroll: ScrollHandle::new(),
            _uri_sub: uri_sub,
            _label_sub: label_sub,
            _search_sub: search_sub,
            _prompt_sub: prompt_sub,
        };
        if let Some(credentials) = initial {
            app.model
                .navigation
                .replace_root(Route::Root(RootTab::Threads));
            app.connect_credentials(credentials, cx);
        }
        app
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
                cx.notify();
            }
            InputEvent::PressEnter { shift, .. } => {
                let step = if *shift { Step::Previous } else { Step::Next };
                let _ = this.model.step_search(step);
                cx.notify();
            }
            _ => {}
        })
    }

    fn subscribe_prompt(
        prompt_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            prompt_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    let value = this.prompt_input.read(cx).value().to_string();
                    this.prompt_empty = value.trim().is_empty();
                    if let Some(id) = this.model.active_thread_id().cloned() {
                        this.model.set_draft(&id, value);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } if !*shift => {
                    if let Some(id) = this.model.active_thread_id().cloned() {
                        this.send_prompt(id, window, cx);
                    }
                }
                _ => {}
            },
        )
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

    fn apply_pairing_link(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.model.navigation.current(), Route::Pair) {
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
        self.credentials = None;
        self.model.connection = ConnectionState::Disconnected;
        self.pairing_status.cancel();
        self.notice = None;
        cx.notify();
    }

    fn attach_session(&mut self, session: RemoteSession, cx: &mut Context<Self>) {
        self.approval_task = None;
        self.approval_checking = false;
        if let Some(previous) = self.session.take() {
            previous.close();
        }
        let host_id = session.credentials().host_id.clone();
        self.credentials = Some(session.credentials().clone());
        self.model.apply_snapshot(session.snapshot());
        self.model.connection = ConnectionState::Connected { host_id };
        self.notice = None;
        self.pair_ready = None;
        self.answering = None;
        self.approval_errors.clear();
        self.answered_approvals.clear();
        self.model
            .navigation
            .replace_root(Route::Root(RootTab::Threads));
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

    fn paste_pairing_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = cx.read_from_clipboard().and_then(|item| item.text());
        if let Some(text) = normalize_paste(raw.as_deref()) {
            self.apply_pairing_link(&text, window, cx);
        } else {
            self.pair_hint = Some("Clipboard is empty".into());
            cx.notify();
        }
    }

    fn disconnect_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.take() {
            session.close();
        }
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
        self.approval_errors.clear();
        self.answered_approvals.clear();
        self.prompt_empty = true;
        self.sending_prompt = false;
        self.model.clear_drafts();
        self.model.close_search();
        self.model.ctrl_active = false;
        self.model.navigation.replace_root(Route::Pair);
        self.uri_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.alias_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.label_input
            .update(cx, |i, cx| i.set_value("iPhone", window, cx));
        self.prompt_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        cx.notify();
    }

    fn retry_connection(&mut self, cx: &mut Context<Self>) {
        if let Some(credentials) = self.credentials.clone() {
            self.connect_credentials(credentials, cx);
        } else {
            self.open_pair(cx);
        }
    }

    fn open_pair(&mut self, cx: &mut Context<Self>) {
        self.model.navigation.push(Route::Pair);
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
                }
            }
            ClientEvent::ThreadEvent { thread_id, event } => {
                let _ = self.model.absorb_event(&thread_id, &event);
            }
            _ => {}
        }
        cx.notify();
    }

    fn open_thread(&mut self, id: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        self.answering = None;
        self.model.open_thread(id.clone());
        let draft = self.model.draft(&id).to_owned();
        self.prompt_empty = draft.trim().is_empty();
        self.prompt_input
            .update(cx, |state, cx| state.set_value(draft, window, cx));
        self.chat_scroll.scroll_to_bottom();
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
        let load = session.dispatch(
            Op::Thread(ThreadOp::Events {
                id: id.clone(),
                after_seq: None,
                before_seq: None,
                limit: None,
                order: Some(Order::Asc),
                kind: None,
                all: true,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| match load.await {
            Ok(OpResult::Events(events)) => {
                _ = this.update(cx, |this, cx| {
                    this.model.seed_events(&id, &events);
                    this.chat_scroll.scroll_to_bottom();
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
        })
        .detach();
        cx.notify();
    }

    fn send_prompt(&mut self, id: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending_prompt {
            return;
        }
        let text = self.prompt_input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(session) = self.session.clone() else {
            self.notice = Some("Not connected to host".into());
            cx.notify();
            return;
        };
        self.sending_prompt = true;
        self.notice = None;
        let sent_id = id.clone();
        let task = session.dispatch(
            Op::Thread(ThreadOp::Input {
                id,
                terminal: None,
                text,
                attachments: Vec::new(),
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
                        _ = window_handle.update(cx, |_, window, cx| {
                            this.prompt_input
                                .update(cx, |i, cx| i.set_value("", window, cx));
                        });
                        this.prompt_empty = true;
                        this.chat_scroll.scroll_to_bottom();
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

    fn render_host_pill(&self, cx: &mut Context<Self>) -> AnyElement {
        let dot = match &self.model.connection {
            ConnectionState::Connected { .. } => added(cx),
            ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => {
                cx.theme().warning
            }
            ConnectionState::Failed(_) => cx.theme().danger,
            ConnectionState::Disconnected => cx.theme().muted_foreground,
        };
        let label = self.host_label();
        h_flex()
            .id("phone-header-host-pill")
            .h(px(32.0))
            .max_w(px(176.0))
            .px(px(10.0))
            .gap(px(6.0))
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .cursor_pointer()
            .ui_observe_as(Facts::button(format!("Host: {label}")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.model
                    .navigation
                    .replace_root(Route::Root(RootTab::Settings));
                cx.notify();
            }))
            .child(div().size(px(8.0)).rounded_full().flex_none().bg(dot))
            .child(
                div()
                    .min_w_0()
                    .type_caption(cx)
                    .ink(cx)
                    .ellipsis()
                    .child(label),
            )
            .into_any_element()
    }

    fn render_header(&self, top: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let route = self.model.navigation.current();
        let can_back = self.model.navigation.can_go_back();
        let title: SharedString = match route {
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
        let on_chat = matches!(
            route,
            Route::Thread {
                tab: ThreadTab::Chat,
                ..
            }
        );
        let open = self.model.search_open;
        let (find_icon, find_label) = if open {
            (IconName::Close, "Close search")
        } else {
            (IconName::Search, "Find in thread")
        };
        let action = icon_action("phone-chat-find", find_icon, find_label)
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
            }));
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
                    .px(px(12.0))
                    .gap(px(8.0))
                    .items_center()
                    .when(can_back, |bar| {
                        bar.child(
                            icon_action("phone-back", IconName::ChevronLeft, "Back").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.model.go_back();
                                    cx.notify();
                                }),
                            ),
                        )
                    })
                    .child(
                        div()
                            .grow()
                            .ellipsis()
                            .when(!can_back, |title| title.pl(px(4.0)))
                            .title_ink(cx)
                            .child(title),
                    )
                    .when(on_threads, |bar| bar.child(self.render_host_pill(cx)))
                    .when(on_chat, |bar| bar.child(action)),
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
                || {
                    div()
                        .size(px(8.0))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground)
                        .into_any_element()
                },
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

    fn render_connection_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let (mark, title, message) = match &self.model.connection {
            ConnectionState::Connecting => (
                Some(Tone::Busy),
                "Connecting to host…",
                "Opening an encrypted direct connection to your host.".to_owned(),
            ),
            ConnectionState::Reconnecting { reason } => {
                (Some(Tone::Busy), "Reconnecting…", reason.clone())
            }
            ConnectionState::Failed(reason) => {
                (Some(Tone::Failed), "Can't reach host", reason.clone())
            }
            ConnectionState::Disconnected => (
                None,
                "Not connected",
                "Pair with Kagan Desktop or a Linux host to see your threads.".to_owned(),
            ),
            ConnectionState::Connected { .. } => (None, "Connected", String::new()),
        };
        let can_retry = self.credentials.is_some()
            && matches!(
                self.model.connection,
                ConnectionState::Reconnecting { .. } | ConnectionState::Failed(_)
            );
        let label = if matches!(self.model.connection, ConnectionState::Disconnected) {
            "Pair a host"
        } else {
            "Pair another host"
        };
        let pair = if can_retry {
            Button::secondary("phone-pair-open", label)
        } else {
            Button::primary("phone-pair-open", label)
        };
        let mut actions = Vec::new();
        if can_retry {
            actions.push(
                Button::primary("phone-retry", "Retry connection")
                    .fill()
                    .h(px(CTA))
                    .on_click(cx.listener(|this, _, _, cx| this.retry_connection(cx)))
                    .into_any_element(),
            );
        }
        actions.push(
            pair.fill()
                .h(px(CTA))
                .on_click(cx.listener(|this, _, _, cx| this.open_pair(cx)))
                .into_any_element(),
        );
        let inner = match mark {
            Some(tone) => tone.mark(cx),
            None => icon(IconName::Cpu, 24.0, cx.theme().muted_foreground).into_any_element(),
        };
        center_panel(inner, title, message, actions, "phone-connection", cx)
    }

    fn render_pair_form(
        &self,
        status: &PairingStatus,
        submit_label: &'static str,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scan_button = Button::secondary("phone-pair-scan", "Scan QR code")
            .icon(IconName::Maximize)
            .fill()
            .h(px(TAP))
            .accessible_name("Scan pairing QR code")
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_qr_scan(window, cx);
            }));
        let paste_button = Button::secondary("phone-pair-uri-paste", "Paste link")
            .icon(IconName::Copy)
            .fill()
            .h(px(TAP))
            .accessible_name("Paste pairing link")
            .on_click(cx.listener(|this, _, window, cx| {
                this.paste_pairing_link(window, cx);
            }));
        let active_host = self.host_label();
        v_flex()
            .gap(px(16.0))
            .child(onboarding_steps(cx))
            .child(
                v_flex()
                    .id("phone-pair-uri")
                    .gap(px(8.0))
                    .child(div().cap_dim(cx).strong().child("Pairing link"))
                    .child(
                        Input::new(&self.uri_input)
                            .large()
                            .body_ink(cx)
                            .aria_label("Pairing link"),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(8.0))
                            .child(div().grow().child(scan_button))
                            .child(div().grow().child(paste_button)),
                    )
                    .when_some(self.pair_ready.as_ref(), |col, ready| {
                        col.child(ready_pair_callout(ready, &active_host, cx))
                    })
                    .when_some(self.pair_hint.as_ref(), |col, hint| {
                        col.child(
                            div()
                                .id("phone-pair-hint")
                                .cap_dim(cx)
                                .line()
                                .child(hint.clone()),
                        )
                    })
                    .when_some(self.uri_error.as_ref(), |col, error| {
                        col.child(field_error("phone-pair-uri-error", error, cx))
                    }),
            )
            .child(
                v_flex()
                    .id("phone-pair-alias")
                    .gap(px(8.0))
                    .child(div().cap_dim(cx).strong().child("Host alias (optional)"))
                    .child(
                        Input::new(&self.alias_input)
                            .large()
                            .body_ink(cx)
                            .aria_label("Host alias"),
                    ),
            )
            .child(
                v_flex()
                    .id("phone-pair-label")
                    .gap(px(8.0))
                    .child(div().cap_dim(cx).strong().child("Device name"))
                    .child(
                        Input::new(&self.label_input)
                            .large()
                            .body_ink(cx)
                            .aria_label("Device name"),
                    )
                    .when_some(self.label_error.as_ref(), |col, error| {
                        col.child(field_error("phone-pair-label-error", error, cx))
                    }),
            )
            .children(pair_status_row(status, cx))
            .child(
                Button::primary("phone-pair-submit", submit_label)
                    .fill()
                    .h(px(CTA))
                    .when(busy, |button| button.loading().disabled(submit_label))
                    .on_click(cx.listener(|this, _, _, cx| this.start_pairing(cx))),
            )
            .into_any_element()
    }

    fn render_pair(&self, cx: &mut Context<Self>) -> AnyElement {
        let submit_label = match &self.pairing_status {
            PairingStatus::Redeeming => "Pairing…",
            PairingStatus::Paired(_) => "Connecting…",
            _ => "Pair & Connect",
        };
        let busy = matches!(
            self.pairing_status,
            PairingStatus::Redeeming | PairingStatus::Paired(_)
        );
        let content = match &self.pairing_status {
            PairingStatus::AwaitingApproval {
                device_id,
                device_name,
                host_name,
                unreachable,
                ..
            } => self.render_awaiting_approval(
                device_id,
                device_name,
                host_name,
                unreachable.as_deref(),
                cx,
            ),
            status => self.render_pair_form(status, submit_label, busy, cx),
        };
        let body =
            v_flex()
                .p(px(20.0))
                .gap(px(20.0))
                .child(
                    h_flex()
                        .gap(px(14.0))
                        .items_center()
                        .child(ringed_mark(cx.theme().action, 44.0))
                        .child(
                            v_flex()
                                .grow()
                                .gap(px(2.0))
                                .child(div().title_ink(cx).child("Pair with your host"))
                                .child(div().cap_dim(cx).line().child(
                                    "Encrypted directly to your host. No account or relay.",
                                )),
                        ),
                )
                .child(content);
        v_flex()
            .id("phone-pair")
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .id("phone-pair-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .child(body),
            )
            .into_any_element()
    }

    fn render_awaiting_approval(
        &self,
        device_id: &str,
        device_name: &str,
        host_name: &str,
        unreachable: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let checking = self.approval_checking;
        let primary_label = if checking {
            "Checking…"
        } else if unreachable.is_some() {
            "Retry"
        } else {
            "Check now"
        };
        let header_mark = if unreachable.is_some() {
            icon(IconName::TriangleAlert, 18.0, cx.theme().warning).into_any_element()
        } else {
            Tone::Busy.mark(cx)
        };
        v_flex()
            .id("phone-pair-awaiting")
            .gap(px(16.0))
            .p(px(16.0))
            .panel(cx)
            .child(
                h_flex()
                    .gap(px(10.0))
                    .items_center()
                    .child(header_mark)
                    .child(
                        div()
                            .grow()
                            .body_ink(cx)
                            .strong()
                            .line()
                            .child("Waiting for approval on your host"),
                    ),
            )
            .child(
                div()
                    .type_caption(cx)
                    .line()
                    .dim(cx)
                    .child("Confirm this code matches in Kagan Desktop → Settings → Remote (or your host CLI) and click Approve."),
            )
            .child(verification_code_box(
                verification_code(device_id),
                short_device_id(device_id),
                cx,
            ))
            .child(
                v_flex()
                    .gap(px(8.0))
                    .child(meta_pair("Device", device_name, cx))
                    .child(meta_pair("Host", host_name, cx)),
            )
            .when_some(unreachable, |col, message| {
                col.child(unreachable_callout(message, cx))
            })
            .child(
                v_flex()
                    .gap(px(8.0))
                    .child(
                        Button::primary("phone-pair-check", primary_label)
                            .fill()
                            .h(px(CTA))
                            .when(checking, |button| {
                                button.loading().disabled("Checking approval")
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.check_approval_now(cx))),
                    )
                    .child(
                        Button::secondary("phone-pair-cancel", "Cancel")
                            .fill()
                            .h(px(TAP))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel_awaiting_approval(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn settings_connection(&self, cx: &mut Context<Self>) -> AnyElement {
        let creds = self
            .credentials
            .as_ref()
            .or_else(|| self.session.as_ref().map(RemoteSession::credentials));
        let (dot, title) = match &self.model.connection {
            ConnectionState::Connected { .. } => (added(cx), "Connected"),
            ConnectionState::Connecting => (cx.theme().warning, "Connecting…"),
            ConnectionState::Reconnecting { .. } => (cx.theme().warning, "Reconnecting…"),
            ConnectionState::Failed(_) => (cx.theme().danger, "Connection failed"),
            ConnectionState::Disconnected => (cx.theme().muted_foreground, "Not connected"),
        };
        let can_retry = creds.is_some()
            && matches!(
                self.model.connection,
                ConnectionState::Reconnecting { .. } | ConnectionState::Failed(_)
            );
        let mut info = v_flex()
            .grow()
            .gap(px(4.0))
            .child(div().body_ink(cx).strong().child(title));
        if let Some(creds) = creds {
            info = info
                .child(
                    div()
                        .type_caption(cx)
                        .ink(cx)
                        .ellipsis()
                        .child(creds.host_display_name()),
                )
                .child(
                    div()
                        .type_caption(cx)
                        .font_family(cx.theme().mono_font_family.clone())
                        .dim(cx)
                        .ellipsis()
                        .child(format!(
                            "{} · {}",
                            short_host_id(&creds.host_id),
                            creds.endpoint
                        )),
                )
                .child(
                    div()
                        .cap_dim(cx)
                        .ellipsis()
                        .child(format!("Device: {}", creds.device_label)),
                );
        }
        let status = h_flex()
            .id("phone-host-status")
            .min_h(px(64.0))
            .px(px(16.0))
            .py(px(12.0))
            .gap(px(12.0))
            .items_center()
            .child(div().size(px(10.0)).rounded_full().flex_none().bg(dot))
            .child(info);
        let mut rows = vec![status.into_any_element()];
        if can_retry {
            rows.push(
                settings_row("phone-host-retry", "Retry connection", true, false, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.retry_connection(cx)))
                    .into_any_element(),
            );
        }
        rows.push(
            settings_row("phone-host-pair", "Pair another host", false, false, cx)
                .on_click(cx.listener(|this, _, _, cx| this.open_pair(cx)))
                .into_any_element(),
        );
        v_flex()
            .gap(px(8.0))
            .child(section_label("Connection", cx))
            .child(grouped("phone-host-connection", stacked(rows, cx), cx))
            .into_any_element()
    }

    fn settings_appearance(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut mode = Segmented::new("phone-mode", "Mode")
            .full_width()
            .height(CTA);
        for (choice, label) in [
            (ThemeChoice::Dark, "Dark"),
            (ThemeChoice::Light, "Light"),
            (ThemeChoice::System, "System"),
        ] {
            mode = mode.segment(Segment::new(
                format!("phone-mode-{label}"),
                label,
                self.model.theme_choice == choice,
                cx.listener(move |this, _, window, cx| {
                    this.select_theme(this.model.theme_id, choice, window, cx);
                }),
            ));
        }
        let resolved = self
            .model
            .theme_choice
            .resolve(ThemeMode::from(window.appearance()));
        let rows = PhoneThemeId::ALL
            .into_iter()
            .map(|id| {
                theme_row(
                    format!("phone-theme-{}", id.short()),
                    id,
                    id == self.model.theme_id,
                    resolved,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_theme(id, this.model.theme_choice, window, cx);
                }))
                .into_any_element()
            })
            .collect();
        v_flex()
            .gap(px(8.0))
            .child(section_label("Appearance", cx))
            .child(mode.render(window, cx))
            .child(grouped("phone-theme", stacked(rows, cx), cx))
            .into_any_element()
    }

    fn render_settings_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut sections = vec![
            self.settings_connection(cx),
            self.settings_appearance(window, cx),
        ];
        if self.session.is_some() {
            let disconnect = settings_row("phone-disconnect-host", "Disconnect", false, true, cx)
                .on_click(cx.listener(|this, _, window, cx| this.disconnect_host(window, cx)))
                .into_any_element();
            sections.push(grouped("phone-host-disconnect", vec![disconnect], cx));
        }
        sections.push(
            div()
                .cap_dim(cx)
                .line()
                .text_center()
                .child("Encrypted directly to your host. No account or relay.")
                .into_any_element(),
        );
        v_flex()
            .id("phone-settings-tab")
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .id("phone-settings-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .child(
                        v_flex()
                            .p(px(16.0))
                            .pb(px(24.0))
                            .gap(px(24.0))
                            .children(sections),
                    ),
            )
            .into_any_element()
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
            .px(px(8.0))
            .pt(px(6.0))
            .pb(bottom)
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
                            this.model.navigation.replace_root(Route::Root(tab));
                            cx.notify();
                        }),
                    )
                }),
            )
            .into_any_element()
    }

    fn render_filter_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let active = self.model.thread_filter;
        let needs_count = self.model.needs_you_count();
        h_flex()
            .id("phone-thread-filters")
            .flex_none()
            .w_full()
            .overflow_x_scroll()
            .px(px(16.0))
            .py(px(8.0))
            .gap(px(8.0))
            .items_center()
            .hair_b(cx)
            .children(ThreadFilter::ALL.into_iter().map(|filter| {
                let selected = filter == active;
                let label = if filter == ThreadFilter::NeedsYou && needs_count > 0 {
                    format!("Needs you · {needs_count}")
                } else {
                    filter.label().to_owned()
                };
                filter_chip(
                    format!("phone-filter-{}", filter.label()),
                    label,
                    selected,
                    filter == ThreadFilter::NeedsYou && needs_count > 0,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.model.set_thread_filter(filter);
                    cx.notify();
                }))
            }))
            .into_any_element()
    }

    fn render_threads(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.model.snapshot.threads.is_empty() && !self.model.connection.is_connected() {
            return self.render_connection_state(cx);
        }
        let rows = self.model.visible_rows();
        let body = if rows.is_empty() {
            let (glyph, title, msg) = match self.model.thread_filter {
                ThreadFilter::All => (
                    IconName::MessagesSquare,
                    "No threads yet",
                    "Threads you start in Kagan Desktop appear here.",
                ),
                ThreadFilter::NeedsYou => (
                    IconName::CircleCheck,
                    "Nothing needs you",
                    "Threads waiting for your approval or reply show up here.",
                ),
                ThreadFilter::Working => (
                    IconName::Loader,
                    "No active threads",
                    "Threads currently running work appear here.",
                ),
                ThreadFilter::Archived => (
                    IconName::Archive,
                    "No archived threads",
                    "Archived threads appear here.",
                ),
            };
            empty_state("phone-threads-empty", glyph, title, msg, cx)
        } else {
            let now = now_ms();
            v_flex()
                .id("phone-threads-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.list_scroll)
                .pb(px(16.0))
                .children(rows.into_iter().map(|row| {
                    let ListRow { kind, label, .. } = row;
                    match kind {
                        ListKind::Project { id, open, .. } => {
                            let target = id.clone();
                            project_row(&id, open, label, cx)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.model.toggle_project(target.clone());
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                        ListKind::Thread { id, indicator, .. } => {
                            let recent =
                                self.model.thread(&id).map_or_else(String::new, |thread| {
                                    recency(thread.latest_attention_at, now)
                                });
                            let tone = indicator_tone(indicator).color(cx);
                            let target = id.clone();
                            thread_row(&id, label, indicator, tone, &recent, cx)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_thread(target.clone(), window, cx);
                                }))
                                .into_any_element()
                        }
                    }
                }))
                .into_any_element()
        };
        v_flex()
            .id("phone-threads")
            .flex_1()
            .min_h_0()
            .child(self.render_filter_bar(cx))
            .child(body)
            .into_any_element()
    }

    fn render_thread(&self, id: &ThreadId, tab: ThreadTab, cx: &mut Context<Self>) -> AnyElement {
        let pending = self.model.pending_for(id);
        let link = self
            .model
            .thread(id)
            .map_or(Link::Acp, |thread| thread.link);
        let available = ThreadTab::tabs_for(link);
        let active_tab = if available.contains(&tab) {
            tab
        } else {
            ThreadTab::default_for(link)
        };
        let tabs = h_flex()
            .id("phone-thread-tabs")
            .flex_none()
            .w_full()
            .px(px(8.0))
            .items_center()
            .hair_b(cx)
            .children(available.iter().copied().map(|item| {
                let badge =
                    (item == ThreadTab::Approvals && !pending.is_empty()).then_some(pending.len());
                let id = format!("phone-tab-{}", item.label());
                underline_tab(id, item.label().into(), item == active_tab, badge, cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if this.model.navigation.set_thread_tab(item) {
                            cx.notify();
                        }
                    }),
                )
            }))
            .when(link == Link::Acp, |bar| {
                bar.child(
                    h_flex()
                        .id("phone-diffs-note")
                        .px(px(8.0))
                        .gap(px(4.0))
                        .items_center()
                        .child(icon(IconName::FileDiff, 13.0, cx.theme().muted_foreground))
                        .child(div().cap_dim(cx).child("View diffs on desktop")),
                )
            });
        let body = match active_tab {
            ThreadTab::Chat => self.render_chat(id, cx),
            ThreadTab::Terminal => self.render_terminal(id, cx),
            ThreadTab::Approvals => self.render_approvals(&pending, false, cx),
        };
        v_flex()
            .id("phone-thread")
            .flex_1()
            .min_h_0()
            .child(tabs)
            .child(body)
            .into_any_element()
    }

    fn chat_search_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let total = self.model.search_matches().len();
        let status = status_text(
            self.model.search_query.trim().is_empty(),
            total,
            self.model.search_current(),
            false,
        );
        let none = total == 0;
        let prev = icon_action("phone-search-prev", IconName::ChevronUp, "Previous match")
            .when(none, |button| button.disabled("No matches"))
            .on_click(cx.listener(|this, _, _, cx| {
                let _ = this.model.step_search(Step::Previous);
                cx.notify();
            }));
        let next = icon_action("phone-search-next", IconName::ChevronDown, "Next match")
            .when(none, |button| button.disabled("No matches"))
            .on_click(cx.listener(|this, _, _, cx| {
                let _ = this.model.step_search(Step::Next);
                cx.notify();
            }));
        h_flex()
            .id("phone-search-bar")
            .flex_none()
            .w_full()
            .items_center()
            .gap(px(8.0))
            .px(px(16.0))
            .py(px(8.0))
            .hair_b(cx)
            .child(
                div().grow().child(
                    Input::new(&self.search_input)
                        .large()
                        .prefix(IconName::Search)
                        .body_ink(cx)
                        .aria_label("Find in thread"),
                ),
            )
            .when(!status.is_empty(), |row| {
                row.child(div().id("chat-search-count").cap_dim(cx).child(status))
            })
            .child(prev)
            .child(next)
            .into_any_element()
    }

    fn chat_composer(&self, id: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let send_id = id.clone();
        let connected = self.model.connection.is_connected();
        let disabled = self.prompt_empty || !connected || self.sending_prompt;
        let reason = if !connected {
            "Reconnect to send messages"
        } else if self.sending_prompt {
            "Sending message…"
        } else {
            "Write a message first"
        };
        v_flex()
            .id("phone-chat-composer")
            .flex_none()
            .w_full()
            .gap(px(6.0))
            .px(px(16.0))
            .py(px(8.0))
            .hair_t(cx)
            .bg(cx.theme().background)
            .when(!connected, |col| {
                col.child(
                    h_flex()
                        .gap(px(6.0))
                        .items_center()
                        .child(icon(
                            IconName::CircleAlert,
                            14.0,
                            cx.theme().muted_foreground,
                        ))
                        .child(div().cap_dim(cx).child("Reconnect to send messages")),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div().grow().min_h(px(TAP)).child(
                            Input::new(&self.prompt_input)
                                .large()
                                .body_ink(cx)
                                .aria_label("Message"),
                        ),
                    )
                    .child(
                        Button::primary(
                            "phone-chat-send",
                            if self.sending_prompt {
                                "Sending…"
                            } else {
                                "Send"
                            },
                        )
                        .w(px(84.0))
                        .h(px(TAP))
                        .when(self.sending_prompt, Button::loading)
                        .when(disabled, |button| button.disabled(reason))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.send_prompt(send_id.clone(), window, cx);
                            },
                        )),
                    ),
            )
            .into_any_element()
    }

    fn render_chat_row(&self, row: &ChatRow, matched: bool, cx: &mut Context<Self>) -> AnyElement {
        let row_id = row.id;
        let expanded = self.model.is_row_expanded(row_id);
        let inner: AnyElement = match &row.kind {
            RowKind::Message {
                role: Role::User,
                text,
                ..
            } => v_flex()
                .w_full()
                .items_end()
                .child(
                    div()
                        .max_w(relative(0.86))
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(16.0))
                        .bg(cx.theme().action.opacity(0.14))
                        .child(div().body_ink(cx).line().child(text.clone())),
                )
                .into_any_element(),
            RowKind::Message {
                role: Role::Agent,
                text,
                ..
            } => div()
                .w_full()
                .child(div().body_ink(cx).line().child(text.clone()))
                .into_any_element(),
            RowKind::Notice(text) => v_flex()
                .w_full()
                .items_center()
                .child(
                    div()
                        .px(px(12.0))
                        .cap_dim(cx)
                        .line()
                        .text_center()
                        .child(text.clone()),
                )
                .into_any_element(),
            RowKind::Thought(thought) => render_thought_row(row_id, &thought.text, expanded, cx),
            RowKind::Work(tool) => render_work_row(row_id, tool, expanded, cx),
            RowKind::Bundle(members) => self.render_group_row(
                row_id,
                IconName::Layers,
                step_count_label(members.len()),
                members,
                expanded,
                cx,
            ),
            RowKind::Turn(turn) => self.render_group_row(
                row_id,
                IconName::CornerDownRight,
                step_count_label(turn.members.len()),
                &turn.members,
                expanded,
                cx,
            ),
        };
        v_flex()
            .id(ElementId::Name(format!("phone-row-{row_id}").into()))
            .w_full()
            .when(matched, |el| {
                el.p(px(8.0))
                    .rounded(px(12.0))
                    .bg(cx.theme().action.opacity(0.16))
            })
            .child(inner)
            .into_any_element()
    }

    fn render_group_row(
        &self,
        row_id: u64,
        glyph: IconName,
        label: String,
        members: &[std::rc::Rc<ChatRow>],
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chevron = if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let matched = self.model.current_match().map(|item| item.row_id);
        v_flex()
            .w_full()
            .gap(px(8.0))
            .child(
                h_flex()
                    .id(ElementId::Name(format!("phone-group-{row_id}").into()))
                    .w_full()
                    .tap()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .ui_observe_as(Facts::button(label.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.model.toggle_row(row_id);
                        cx.notify();
                    }))
                    .child(icon(glyph, 15.0, cx.theme().muted_foreground))
                    .child(div().grow().type_caption(cx).strong().ink(cx).child(label))
                    .child(icon(chevron, 14.0, cx.theme().muted_foreground)),
            )
            .when(expanded, |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .pl(px(12.0))
                        .gap(px(8.0))
                        .border_l_2()
                        .border_color(cx.theme().border)
                        .children(members.iter().map(|member| {
                            self.render_chat_row(member, matched == Some(member.id), cx)
                        })),
                )
            })
            .into_any_element()
    }

    fn render_chat(&self, id: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let search = self.model.search_open.then(|| self.chat_search_bar(cx));
        let matched = self.model.current_match().map(|item| item.row_id);
        let body = match self.model.transcript(id) {
            None if self.model.connection.is_connected() => loading_state(
                "phone-chat-loading",
                "Loading conversation…",
                "Fetching messages from this thread.",
                cx,
            ),
            None => empty_state(
                "phone-chat-empty",
                IconName::CircleAlert,
                "Not connected",
                "Messages load when the host reconnects.",
                cx,
            ),
            Some(transcript) if transcript.rows.is_empty() => empty_state(
                "phone-chat-empty",
                IconName::MessagesSquare,
                "No messages yet",
                "Send a message below to start the conversation.",
                cx,
            ),
            Some(transcript) => v_flex()
                .id("phone-chat-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.chat_scroll)
                .child(
                    v_flex().w_full().p(px(16.0)).gap(px(14.0)).children(
                        transcript
                            .rows
                            .iter()
                            .map(|row| self.render_chat_row(row, matched == Some(row.id), cx)),
                    ),
                )
                .into_any_element(),
        };
        v_flex()
            .id("phone-chat")
            .flex_1()
            .min_h_0()
            .when_some(search, gpui::ParentElement::child)
            .child(body)
            .child(self.chat_composer(id, cx))
            .into_any_element()
    }

    fn render_terminal(&self, id: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let grid = self
            .session
            .as_ref()
            .and_then(|session| session.grid(id, None));
        let view = match grid {
            Some(grid) => {
                let font_size = px(type_mono(cx));
                let family = cx.theme().mono_font_family.clone();
                canvas(
                    |_, _, _| {},
                    move |bounds: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
                        let font = Font {
                            family: family.clone(),
                            weight: FontWeight::NORMAL,
                            ..Default::default()
                        };
                        let cell = cell_size_from(None, font_size);
                        let _ = dimensions(bounds.size, cell);
                        GridRenderer::default().paint(
                            &TerminalPaint {
                                grid: &grid,
                                bounds,
                                cell,
                                font: &font,
                                font_size,
                                live: true,
                                focused: true,
                                window_active: true,
                            },
                            window,
                            cx,
                        );
                    },
                )
                .size_full()
                .into_any_element()
            }
            None => empty_state(
                "phone-terminal-empty",
                IconName::SquareTerminal,
                "No terminal screen",
                "Start a terminal thread in Kagan Desktop to use the live shell here.",
                cx,
            ),
        };
        let ctrl = self.model.ctrl_active;
        let keybar = v_flex()
            .id("phone-keybar")
            .flex_none()
            .w_full()
            .gap(px(8.0))
            .px(px(8.0))
            .py(px(8.0))
            .hair_t(cx)
            .bg(cx.theme().background)
            .children(
                [
                    vec![SoftKey::Esc, SoftKey::Tab, SoftKey::Ctrl],
                    vec![SoftKey::Left, SoftKey::Up, SoftKey::Down, SoftKey::Right],
                ]
                .into_iter()
                .map(|keys| {
                    h_flex()
                        .w_full()
                        .gap(px(8.0))
                        .children(keys.into_iter().map(|key| {
                            let id = id.clone();
                            touch_key(key, ctrl && key == SoftKey::Ctrl, cx).on_click(cx.listener(
                                move |this, _, _, cx| this.send_soft_key(id.clone(), key, cx),
                            ))
                        }))
                }),
            );
        v_flex()
            .id("phone-terminal")
            .flex_1()
            .min_h_0()
            .child(div().flex_1().min_h_0().overflow_hidden().child(view))
            .child(keybar)
            .into_any_element()
    }

    fn approval_header(
        &self,
        asked: &PendingInteraction,
        root: bool,
        standalone: bool,
        age: String,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !root {
            return (!age.is_empty()).then(|| div().cap_dim(cx).child(age).into_any_element());
        }
        let thread_label = if standalone {
            "Kagan Host".to_owned()
        } else {
            self.model
                .thread(&asked.thread_id)
                .map_or_else(|| "Thread".to_owned(), |thread| thread.title.clone())
        };
        let target_thread = (!standalone).then(|| asked.thread_id.clone());
        let mut header = h_flex()
            .id(ElementId::Name(
                format!("phone-approval-thread-{}", asked.id.0).into(),
            ))
            .min_h(px(32.0))
            .gap(px(6.0))
            .items_center()
            .child(icon(
                if standalone {
                    IconName::Cpu
                } else {
                    IconName::MessagesSquare
                },
                14.0,
                cx.theme().muted_foreground,
            ))
            .child(
                div()
                    .grow()
                    .cap_dim(cx)
                    .strong()
                    .ellipsis()
                    .child(thread_label),
            );
        if !age.is_empty() {
            header = header.child(div().cap_dim(cx).child(age));
        }
        if let Some(thread_id) = target_thread {
            header = header
                .cursor_pointer()
                .child(icon(
                    IconName::ChevronRight,
                    14.0,
                    cx.theme().muted_foreground,
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_thread(thread_id.clone(), window, cx);
                }));
        }
        Some(header.into_any_element())
    }

    fn approval_option_button(
        &self,
        asked: &PendingInteraction,
        standalone: bool,
        option: &kg_domain::InteractionOption,
        fill: Fill,
        answered: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thread_id = (!standalone).then(|| asked.thread_id.clone());
        let interaction_id = asked.id.clone();
        let option_id = option.id.clone();
        let option_label = option.label.clone();
        let busy = self
            .answering
            .as_ref()
            .is_some_and(|(id, _)| id == &asked.id);
        let current = self
            .answering
            .as_ref()
            .is_some_and(|(id, picked)| id == &asked.id && picked == &option.id);
        let disabled = busy || answered;
        let id = format!("phone-answer-{}-{}", asked.id.0, option.id);
        if option.role == Some(OptionRole::Destructive) {
            let danger = cx.theme().danger;
            let label = option.label.clone();
            return h_flex()
                .id(ElementId::Name(id.into()))
                .w_full()
                .h(px(TAP))
                .px(px(14.0))
                .gap(px(8.0))
                .items_center()
                .justify_center()
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(danger.opacity(if disabled { 0.2 } else { 0.45 }))
                .bg(danger.opacity(if disabled { 0.06 } else { 0.14 }))
                .when(!disabled, gpui::Styled::cursor_pointer)
                .ui_observe_as(Facts::button(label.clone()))
                .when(!disabled, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.answer_approval(
                            thread_id.clone(),
                            interaction_id.clone(),
                            option_id.clone(),
                            option_label.clone(),
                            cx,
                        );
                    }))
                })
                .child(icon(IconName::TriangleAlert, 16.0, danger))
                .child(
                    div()
                        .type_body(cx)
                        .strong()
                        .text_color(danger)
                        .child(if current {
                            "Sending…".to_owned()
                        } else {
                            label
                        }),
                )
                .into_any_element();
        }
        let button = match fill {
            Fill::Action => Button::primary(id, option.label.clone()),
            Fill::Quiet => Button::secondary(id, option.label.clone()),
        };
        button
            .fill()
            .h(px(TAP))
            .when(current, Button::loading)
            .when(disabled, |button| {
                button.disabled(if answered {
                    "Answered"
                } else {
                    "Sending answer…"
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.answer_approval(
                    thread_id.clone(),
                    interaction_id.clone(),
                    option_id.clone(),
                    option_label.clone(),
                    cx,
                );
            }))
            .into_any_element()
    }

    fn approval_card(
        &self,
        asked: &PendingInteraction,
        root: bool,
        standalone: bool,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self
            .answering
            .as_ref()
            .is_some_and(|(id, _)| id == &asked.id);
        let answered = self.answered_approvals.get(&asked.id).cloned();
        let inline_error = self.approval_errors.get(&asked.id).cloned();
        let header =
            self.approval_header(asked, root, standalone, recency(asked.created_at, now), cx);
        let detail = asked
            .detail
            .as_ref()
            .map(|detail| approval_detail(detail, cx));
        let options: Vec<AnyElement> = answers(&asked.options, asked.is_permission())
            .into_iter()
            .map(|(option, fill)| {
                self.approval_option_button(
                    asked,
                    standalone,
                    &option,
                    fill,
                    answered.is_some(),
                    cx,
                )
            })
            .collect();
        card_chrome(
            ElementId::Name(format!("phone-approval-{}", asked.id.0).into()),
            CardStyle::Question,
            cx,
        )
        .when_some(header, gpui::ParentElement::child)
        .child(
            div()
                .body_ink(cx)
                .strong()
                .line()
                .child(asked.title.clone()),
        )
        .when_some(detail, gpui::ParentElement::child)
        .when_some(inline_error, |card, error| {
            card.child(field_error(
                format!("phone-approval-err-{}", asked.id.0),
                &error,
                cx,
            ))
        })
        .when(busy, |card| {
            card.child(div().cap_dim(cx).child("Sending answer…"))
        })
        .when_some(answered.as_ref(), |card, label| {
            card.child(approval_answered_badge(label, cx))
        })
        .when(answered.is_none(), |card| {
            card.child(v_flex().w_full().gap(px(8.0)).children(options))
        })
        .into_any_element()
    }

    fn render_approvals(
        &self,
        pending: &[PendingInteraction],
        root: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if pending.is_empty() {
            return empty_state(
                "phone-approvals-empty",
                IconName::CircleCheck,
                "No pending approvals",
                if root {
                    "Approvals from your threads show up here."
                } else {
                    "Nothing is waiting on you in this thread."
                },
                cx,
            );
        }
        let now = now_ms();
        let cards = pending.iter().map(|asked| {
            let standalone = root
                && self
                    .model
                    .snapshot
                    .standalone_approvals
                    .iter()
                    .any(|item| item.id == asked.id);
            self.approval_card(asked, root, standalone, now, cx)
        });
        v_flex()
            .id(if root {
                "phone-approvals"
            } else {
                "phone-thread-approvals"
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .p(px(16.0))
                    .pb(px(24.0))
                    .gap(px(12.0))
                    .children(cards),
            )
            .into_any_element()
    }
}

impl Render for PhoneApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let insets = window.insets();
        let top = insets.safe_area.top;
        let bottom = insets.safe_area.bottom.max(insets.ime.bottom);
        let show_tabs = self.model.active_root_tab().is_some();
        let banner = self.render_banner(cx);
        let body = match self.model.navigation.current().clone() {
            Route::Pair => self.render_pair(cx),
            Route::Threads | Route::Root(RootTab::Threads) | Route::NewThread => {
                self.render_threads(cx)
            }
            Route::Root(RootTab::Approvals) => {
                let all: Vec<PendingInteraction> = self
                    .model
                    .snapshot
                    .pending_interactions
                    .iter()
                    .chain(self.model.snapshot.standalone_approvals.iter())
                    .cloned()
                    .collect();
                self.render_approvals(&all, true, cx)
            }
            Route::Root(RootTab::Settings) => self.render_settings_tab(window, cx),
            Route::Thread { id, tab } => self.render_thread(&id, tab, cx),
        };
        v_flex()
            .id("phone-root")
            .size_full()
            .bg(cx.theme().background)
            .ink(cx)
            .child(self.render_header(top, cx))
            .when_some(banner, gpui::ParentElement::child)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .when(!show_tabs, |body| body.pb(bottom))
                    .child(body),
            )
            .when(show_tabs, |root| {
                root.child(self.render_tab_bar(bottom, cx))
            })
    }
}

fn icon(name: IconName, size: f32, color: Hsla) -> Icon {
    Icon::new(name).with_size(px(size)).text_color(color)
}

fn icon_action(id: &'static str, glyph: IconName, label: &'static str) -> Button {
    Button::quiet(id, "")
        .icon(glyph)
        .accessible_name(label)
        .square(TAP)
}

fn verification_code_box(code: String, short_id: String, cx: &App) -> AnyElement {
    v_flex()
        .id("phone-pair-code")
        .items_center()
        .gap(px(6.0))
        .py(px(16.0))
        .px(px(12.0))
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .child(div().cap_dim(cx).strong().child("Verification code"))
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(24.0))
                .strong()
                .ink(cx)
                .child(code),
        )
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .cap_dim(cx)
                .child(short_id),
        )
        .into_any_element()
}

fn unreachable_callout(message: &str, cx: &App) -> AnyElement {
    let warn = cx.theme().warning;
    h_flex()
        .id("phone-pair-unreachable")
        .gap(px(8.0))
        .p(px(12.0))
        .items_start()
        .rounded(px(8.0))
        .border_1()
        .border_color(warn.opacity(0.4))
        .bg(warn.opacity(0.12))
        .child(icon(IconName::TriangleAlert, 16.0, warn))
        .child(
            div()
                .grow()
                .type_caption(cx)
                .line()
                .ink(cx)
                .child(message.to_owned()),
        )
        .into_any_element()
}

fn approval_answered_badge(label: &str, cx: &App) -> AnyElement {
    let ok = added(cx);
    h_flex()
        .gap(px(8.0))
        .p(px(10.0))
        .items_center()
        .rounded(px(8.0))
        .bg(ok.opacity(0.12))
        .child(icon(IconName::CircleCheck, 16.0, ok))
        .child(
            div()
                .type_caption(cx)
                .strong()
                .text_color(ok)
                .child(format!("Answered · {label}")),
        )
        .into_any_element()
}

fn render_thought_row(
    row_id: u64,
    text: &str,
    expanded: bool,
    cx: &mut Context<PhoneApp>,
) -> AnyElement {
    let preview = one_line_preview(text, 64);
    let has_preview = !expanded && !preview.is_empty();
    let chevron = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    v_flex()
        .w_full()
        .rounded(px(12.0))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .child(
            h_flex()
                .id(ElementId::Name(format!("phone-thought-{row_id}").into()))
                .w_full()
                .tap()
                .px(px(12.0))
                .gap(px(8.0))
                .items_center()
                .ui_observe_as(Facts::button(if expanded {
                    "Collapse thought"
                } else {
                    "Expand thought"
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.model.toggle_row(row_id);
                    cx.notify();
                }))
                .child(icon(IconName::Brain, 15.0, cx.theme().muted_foreground))
                .child(div().cap_dim(cx).strong().child("Thought"))
                .when(has_preview, |row| {
                    row.child(div().grow().cap_dim(cx).ellipsis().child(preview))
                })
                .when(!has_preview, |row| row.child(div().grow()))
                .child(icon(chevron, 14.0, cx.theme().muted_foreground)),
        )
        .when(expanded, |card| {
            card.child(
                div()
                    .px(px(12.0))
                    .pb(px(12.0))
                    .pt(px(4.0))
                    .hair_t(cx)
                    .body_ink(cx)
                    .dim(cx)
                    .line()
                    .child(text.to_owned()),
            )
        })
        .into_any_element()
}

fn work_row_details(tool: &ToolRow, title: &str, cx: &App) -> Vec<AnyElement> {
    let mut details: Vec<AnyElement> = Vec::new();
    if let Some(name) = tool.call.name.as_deref().filter(|name| *name != title) {
        details.push(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .cap_dim(cx)
                .child(name.to_owned())
                .into_any_element(),
        );
    }
    if !tool.call.locations.is_empty() {
        let paths = tool
            .call
            .locations
            .iter()
            .map(|loc| loc.path.clone())
            .collect::<Vec<_>>()
            .join(", ");
        details.push(div().cap_dim(cx).line().child(paths).into_any_element());
    }
    if let Some(input) = &tool.call.input {
        details.push(
            div()
                .p(px(8.0))
                .rounded(px(8.0))
                .bg(cx.theme().background)
                .font_family(cx.theme().mono_font_family.clone())
                .cap_dim(cx)
                .line()
                .child(truncate_block(&input.to_string(), 320))
                .into_any_element(),
        );
    }
    if let Some(output) = tool.call.output.as_deref().filter(|s| !s.trim().is_empty()) {
        details.push(
            div()
                .p(px(8.0))
                .rounded(px(8.0))
                .bg(cx.theme().background)
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .ink(cx)
                .line()
                .child(truncate_block(output, 480))
                .into_any_element(),
        );
    }
    if !tool.call.diff.is_empty() {
        details.push(
            h_flex()
                .gap(px(6.0))
                .items_center()
                .child(icon(IconName::FileDiff, 13.0, cx.theme().muted_foreground))
                .child(div().cap_dim(cx).child("View diffs on desktop"))
                .into_any_element(),
        );
    }
    if details.is_empty() {
        details.push(
            div()
                .cap_dim(cx)
                .child("No additional output recorded.")
                .into_any_element(),
        );
    }
    details
}

fn render_work_row(
    row_id: u64,
    tool: &ToolRow,
    expanded: bool,
    cx: &mut Context<PhoneApp>,
) -> AnyElement {
    let title = tool
        .call
        .title
        .clone()
        .or_else(|| tool.call.name.clone())
        .unwrap_or_else(|| "Tool call".into());
    let chevron = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let status_mark = tool_status_glyph(tool.call.status, cx);
    let details = expanded.then(|| work_row_details(tool, &title, cx));
    v_flex()
        .w_full()
        .rounded(px(12.0))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .child(
            h_flex()
                .id(ElementId::Name(format!("phone-work-{row_id}").into()))
                .w_full()
                .tap()
                .px(px(12.0))
                .py(px(8.0))
                .gap(px(8.0))
                .items_center()
                .ui_observe_as(Facts::button(title.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.model.toggle_row(row_id);
                    cx.notify();
                }))
                .child(status_mark)
                .child(div().grow().type_caption(cx).ink(cx).line().child(title))
                .child(icon(chevron, 14.0, cx.theme().muted_foreground)),
        )
        .when_some(details, |card, items| {
            card.child(
                v_flex()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .pb(px(12.0))
                    .pt(px(8.0))
                    .hair_t(cx)
                    .children(items),
            )
        })
        .into_any_element()
}

fn onboarding_steps(cx: &App) -> AnyElement {
    let steps = [
        "1. Open Kagan Desktop → Settings → Remote, or run kg host pair on Linux.",
        "2. Scan the QR code or copy the pairing link.",
        "3. Tap Pair & Connect to pair this device.",
    ];
    v_flex()
        .id("phone-pair-steps")
        .gap(px(6.0))
        .p(px(14.0))
        .panel(cx)
        .children(
            steps
                .into_iter()
                .map(|step| div().cap_dim(cx).line().child(step)),
        )
        .into_any_element()
}

fn ready_pair_callout(ready: &ReadyPair, active_host: &str, cx: &App) -> AnyElement {
    let ok = added(cx);
    v_flex()
        .id("phone-pair-ready")
        .gap(px(6.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(ok.opacity(0.4))
        .bg(ok.opacity(0.12))
        .child(
            h_flex()
                .gap(px(8.0))
                .items_center()
                .child(icon(IconName::CircleCheck, 16.0, ok))
                .child(div().type_caption(cx).strong().ink(cx).child("Ready to pair")),
        )
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .cap_dim(cx)
                .ellipsis()
                .child(format!(
                    "{} · {}",
                    short_host_id(&ready.host_id),
                    ready.endpoint
                )),
        )
        .when(ready.replacing_active, |col| {
            col.child(div().cap_dim(cx).line().child(format!(
                "Connected to {active_host}. Pairing switches hosts only when you tap Pair & Connect."
            )))
        })
        .into_any_element()
}

fn field_error(id: impl Into<SharedString>, message: &str, cx: &App) -> AnyElement {
    let danger = cx.theme().danger;
    h_flex()
        .id(ElementId::Name(id.into()))
        .gap(px(6.0))
        .items_start()
        .child(icon(IconName::CircleAlert, 15.0, danger))
        .child(
            div()
                .grow()
                .type_caption(cx)
                .line()
                .text_color(danger)
                .child(message.to_owned()),
        )
        .into_any_element()
}

fn meta_pair(label: &'static str, value: &str, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .gap(px(8.0))
        .items_center()
        .child(div().cap_dim(cx).child(label))
        .child(
            div()
                .grow()
                .type_caption(cx)
                .strong()
                .ink(cx)
                .text_right()
                .ellipsis()
                .child(value.to_owned()),
        )
        .into_any_element()
}

fn filter_chip(
    id: String,
    label: String,
    selected: bool,
    highlight: bool,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let (fill, edge, ink) = if selected {
        (
            cx.theme().action,
            cx.theme().action,
            cx.theme().primary_foreground,
        )
    } else if highlight {
        (
            cx.theme().warning.opacity(0.14),
            cx.theme().warning.opacity(0.4),
            cx.theme().warning,
        )
    } else {
        (cx.theme().muted, cx.theme().border, cx.theme().foreground)
    };
    h_flex()
        .id(ElementId::Name(id.into()))
        .flex_none()
        .h(px(TAP))
        .px(px(14.0))
        .rounded_full()
        .border_1()
        .border_color(edge)
        .bg(fill)
        .items_center()
        .justify_center()
        .cursor_pointer()
        .ui_observe_as(tab_facts(label.clone(), selected))
        .child(
            div()
                .type_caption(cx)
                .strong()
                .text_color(ink)
                .whitespace_nowrap()
                .child(label),
        )
}

fn circle_mark(inner: AnyElement, cx: &App) -> AnyElement {
    div()
        .mb(px(8.0))
        .size(px(56.0))
        .rounded_full()
        .bg(cx.theme().muted)
        .flex()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

fn center_panel(
    inner: AnyElement,
    title: &'static str,
    message: String,
    actions: Vec<AnyElement>,
    id: &'static str,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(id)
        .flex_1()
        .items_center()
        .justify_center()
        .px(px(24.0))
        .gap(px(16.0))
        .text_center()
        .child(circle_mark(inner, cx))
        .child(
            v_flex()
                .items_center()
                .gap(px(8.0))
                .child(div().title_ink(cx).child(title))
                .child(
                    div()
                        .max_w(px(300.0))
                        .body_ink(cx)
                        .line()
                        .dim(cx)
                        .child(message),
                ),
        )
        .when(!actions.is_empty(), |col| {
            col.child(
                v_flex()
                    .w_full()
                    .max_w(px(320.0))
                    .gap(px(8.0))
                    .children(actions),
            )
        })
        .into_any_element()
}

fn empty_state(
    id: &'static str,
    glyph: IconName,
    title: &'static str,
    message: &'static str,
    cx: &App,
) -> AnyElement {
    let inner = icon(glyph, 24.0, cx.theme().muted_foreground).into_any_element();
    center_panel(inner, title, message.to_owned(), Vec::new(), id, cx)
}

fn loading_state(
    id: &'static str,
    title: &'static str,
    message: &'static str,
    cx: &App,
) -> AnyElement {
    center_panel(
        Tone::Busy.mark(cx),
        title,
        message.to_owned(),
        Vec::new(),
        id,
        cx,
    )
}

fn project_row(
    id: &kg_domain::ProjectId,
    open: bool,
    label: SharedString,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let glyph = if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    h_flex()
        .id(ElementId::Name(format!("phone-project-{}", id.0).into()))
        .w_full()
        .h(px(44.0))
        .px(px(16.0))
        .pt(px(8.0))
        .gap(px(8.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts::button(label.clone()))
        .child(icon(glyph, 14.0, cx.theme().muted_foreground))
        .child(
            div()
                .grow()
                .ellipsis()
                .type_caption(cx)
                .strong()
                .dim(cx)
                .child(label),
        )
}

fn thread_row(
    id: &ThreadId,
    label: SharedString,
    indicator: ThreadIndicator,
    tone: Hsla,
    recent: &str,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let status = status_word(indicator);
    let meta = if recent.is_empty() {
        status.to_owned()
    } else {
        format!("{status} · {recent}")
    };
    let meta_color = match indicator {
        ThreadIndicator::Needs => cx.theme().warning,
        ThreadIndicator::Failed => cx.theme().danger,
        _ => cx.theme().muted_foreground,
    };
    let hover = cx.theme().list_hover;
    h_flex()
        .id(ElementId::Name(format!("phone-thread-{}", id.0).into()))
        .w_full()
        .min_h(px(62.0))
        .px(px(16.0))
        .py(px(10.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .hair_b(cx)
        .hover(move |style| style.bg(hover))
        .ui_observe_as(Facts::button(label.clone()))
        .child(div().size(px(9.0)).rounded_full().flex_none().bg(tone))
        .child(
            v_flex()
                .grow()
                .gap(px(4.0))
                .child(div().type_body(cx).strong().ink(cx).ellipsis().child(label))
                .child(div().type_caption(cx).text_color(meta_color).child(meta)),
        )
        .child(icon(
            IconName::ChevronRight,
            15.0,
            cx.theme().muted_foreground,
        ))
}

fn tab_facts(label: String, selected: bool) -> Facts {
    Facts {
        selected: Some(selected),
        ..Facts::button(label)
    }
}

fn underline_tab(
    id: String,
    label: SharedString,
    active: bool,
    badge: Option<usize>,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let accessible = badge.map_or_else(
        || label.to_string(),
        |count| format!("{label}, {count} pending"),
    );
    let ink = if active {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    v_flex()
        .id(ElementId::Name(id.into()))
        .relative()
        .flex_1()
        .tap()
        .items_center()
        .justify_center()
        .ui_observe_as(tab_facts(accessible, active))
        .child(
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .type_body(cx)
                        .when(active, PhoneExt::strong)
                        .text_color(ink)
                        .child(label),
                )
                .when_some(badge, |row, count| row.child(badge_mark(count, cx))),
        )
        .when(active, |tab| {
            tab.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(2.0))
                    .bg(cx.theme().action),
            )
        })
}

fn root_tab(
    id: String,
    label: &'static str,
    glyph: IconName,
    active: bool,
    badge: Option<usize>,
    cx: &App,
) -> Observed<Stateful<Div>> {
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
        .min_h(px(54.0))
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .cursor_pointer()
        .ui_observe_as(tab_facts(accessible, active))
        .child(
            h_flex()
                .items_center()
                .gap(px(4.0))
                .child(icon(glyph, 22.0, ink))
                .when_some(badge, |row, count| row.child(badge_mark(count, cx))),
        )
        .child(
            div()
                .type_caption(cx)
                .when(active, PhoneExt::strong)
                .text_color(ink)
                .child(label),
        )
}

fn badge_mark(count: usize, cx: &App) -> AnyElement {
    h_flex()
        .min_w(px(18.0))
        .h(px(18.0))
        .px(px(5.0))
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(cx.theme().warning)
        .child(
            div()
                .type_caption(cx)
                .strong()
                .text_color(cx.theme().warning_foreground)
                .child(count.to_string()),
        )
        .into_any_element()
}

fn pair_status_row(status: &PairingStatus, cx: &App) -> Option<AnyElement> {
    let (text, failed) = match status {
        PairingStatus::Idle => return None,
        PairingStatus::Redeeming => ("Pairing with host…".to_owned(), false),
        PairingStatus::Paired(outcome) => (
            format!("Connecting to {}…", short_host_id(&outcome.host_id)),
            false,
        ),
        PairingStatus::AwaitingApproval { device_id, .. } => (
            format!("Waiting for approval for {}", short_device_id(device_id)),
            false,
        ),
        PairingStatus::Failed(message) => (message.clone(), true),
    };
    let color = if failed {
        cx.theme().danger
    } else {
        cx.theme().muted_foreground
    };
    Some(
        h_flex()
            .id("phone-pair-status")
            .gap(px(8.0))
            .items_center()
            .ui_observe_as(Facts::label("Pairing status", text.clone()))
            .when(failed, |row| {
                row.child(icon(IconName::CircleAlert, 16.0, color))
            })
            .child(
                div()
                    .grow()
                    .type_caption(cx)
                    .line()
                    .text_color(color)
                    .child(text),
            )
            .into_any_element(),
    )
}

pub(crate) fn normalize_paste(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn section_label(label: &'static str, cx: &App) -> AnyElement {
    div()
        .px(px(4.0))
        .cap_dim(cx)
        .strong()
        .child(label)
        .into_any_element()
}

fn grouped(id: &'static str, children: Vec<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .id(id)
        .w_full()
        .panel(cx)
        .overflow_hidden()
        .children(children)
        .into_any_element()
}

fn stacked(items: Vec<AnyElement>, cx: &App) -> Vec<AnyElement> {
    let mut out = Vec::with_capacity(items.len() * 2);
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            out.push(
                div()
                    .w_full()
                    .h(px(1.0))
                    .bg(cx.theme().border)
                    .into_any_element(),
            );
        }
        out.push(item);
    }
    out
}

fn theme_row(
    id: impl Into<SharedString>,
    theme: PhoneThemeId,
    selected: bool,
    mode: ThemeMode,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let palette = theme.palette(mode);
    h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .min_h(px(52.0))
        .px(px(16.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts::button(theme.label()))
        .child(
            div()
                .size(px(28.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(token_color(palette.line))
                .bg(token_color(palette.bg))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(10.0))
                        .rounded_full()
                        .bg(token_color(palette.action.unwrap_or(palette.accent))),
                ),
        )
        .child(div().grow().body_ink(cx).ellipsis().child(theme.label()))
        .when(selected, |row| {
            row.child(icon(IconName::Check, 18.0, cx.theme().action))
        })
}

fn settings_row(
    id: impl Into<SharedString>,
    title: &'static str,
    retry: bool,
    destructive: bool,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let color = if destructive {
        cx.theme().danger
    } else {
        cx.theme().foreground
    };
    h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .min_h(px(CTA))
        .px(px(16.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts::button(title))
        .when(retry, |row| {
            row.child(icon(IconName::RotateCw, 15.0, cx.theme().action))
        })
        .child(
            div()
                .grow()
                .body_ink(cx)
                .ellipsis()
                .text_color(color)
                .child(title),
        )
        .when(!destructive && !retry, |row| {
            row.child(icon(
                IconName::ChevronRight,
                15.0,
                cx.theme().muted_foreground,
            ))
        })
}

fn touch_key(key: SoftKey, selected: bool, cx: &App) -> Observed<Stateful<Div>> {
    let label = key.label();
    let (fill, edge, ink) = if selected {
        (
            cx.theme().action,
            cx.theme().action,
            cx.theme().primary_foreground,
        )
    } else {
        (cx.theme().muted, cx.theme().border, cx.theme().foreground)
    };
    h_flex()
        .id(ElementId::Name(SharedString::from(key.id())))
        .flex_1()
        .tap()
        .items_center()
        .justify_center()
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(edge)
        .bg(fill)
        .ui_observe_as(tab_facts(label.to_owned(), selected))
        .child(div().type_caption(cx).strong().text_color(ink).child(label))
}

fn approval_detail(detail: &kg_domain::ApprovalDetail, cx: &App) -> AnyElement {
    let mut col = v_flex().gap(px(8.0));
    if let Some(source) = &detail.source {
        col = col.child(div().cap_dim(cx).child(source.clone()));
    }
    if let Some(command) = &detail.command {
        col = col.child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(cx.theme().background)
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .ink(cx)
                .line()
                .child(command.clone()),
        );
    }
    if let Some(path) = &detail.path {
        col = col.child(div().cap_dim(cx).child(path.clone()));
    }
    if !detail.powers.is_empty() {
        let powers = detail
            .powers
            .iter()
            .map(|power| {
                h_flex()
                    .gap(px(6.0))
                    .items_start()
                    .child(div().cap_dim(cx).child("•"))
                    .child(
                        div()
                            .grow()
                            .type_caption(cx)
                            .line()
                            .ink(cx)
                            .child(power.clone()),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        col = col.child(
            v_flex()
                .gap(px(4.0))
                .child(div().cap_dim(cx).strong().child("Powers"))
                .children(powers),
        );
    }
    if let Some(caution) = &detail.caution {
        let warn = cx.theme().warning;
        col = col.child(
            h_flex()
                .gap(px(8.0))
                .p(px(10.0))
                .items_start()
                .rounded(px(8.0))
                .border_1()
                .border_color(warn.opacity(0.4))
                .bg(warn.opacity(0.12))
                .child(icon(IconName::TriangleAlert, 15.0, warn))
                .child(
                    div()
                        .grow()
                        .type_caption(cx)
                        .line()
                        .text_color(warn)
                        .child(caution.clone()),
                ),
        );
    }
    col.into_any_element()
}

fn tool_status_glyph(status: Option<ToolStatus>, cx: &App) -> AnyElement {
    match status {
        Some(ToolStatus::Completed) => {
            icon(IconName::CircleCheck, 15.0, added(cx)).into_any_element()
        }
        Some(ToolStatus::Failed) => {
            icon(IconName::CircleAlert, 15.0, cx.theme().danger).into_any_element()
        }
        Some(ToolStatus::Interrupted) => {
            icon(IconName::CircleStop, 15.0, cx.theme().muted_foreground).into_any_element()
        }
        Some(ToolStatus::InProgress | ToolStatus::Pending) => Tone::Busy.mark(cx),
        None => icon(IconName::Wrench, 15.0, cx.theme().muted_foreground).into_any_element(),
    }
}

pub(crate) fn step_count_label(count: usize) -> String {
    if count == 1 {
        "1 step".to_owned()
    } else {
        format!("{count} steps")
    }
}

pub(crate) fn one_line_preview(text: &str, max_chars: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(crate) fn truncate_block(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(crate) fn status_word(indicator: ThreadIndicator) -> &'static str {
    match indicator {
        ThreadIndicator::Needs => "Needs you",
        ThreadIndicator::Working => "Working",
        ThreadIndicator::Failed => "Failed",
        ThreadIndicator::Unread => "Unread",
        ThreadIndicator::Idle => "Idle",
        ThreadIndicator::Ended => "Ended",
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

pub(crate) fn recency(at: Timestamp, now: i64) -> String {
    if at.0 <= 0 {
        return String::new();
    }
    let age = now.saturating_sub(at.0).max(0);
    if age < 60_000 {
        "now".into()
    } else if age < 3_600_000 {
        format!("{}m ago", age / 60_000)
    } else if age < 86_400_000 {
        format!("{}h ago", age / 3_600_000)
    } else {
        format!("{}d ago", age / 86_400_000)
    }
}
