use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, ElementId, Entity, Focusable as _,
    Font, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, Styled,
    Subscription, Task, Window, canvas, div, px, relative,
};
use kg_client::ClientEvent;
use kg_domain::{
    Op, OpError, OpResult, Order, PendingInteraction, PendingInteractionId, Role, ThreadId,
    ThreadIndicator, ThreadOp, Timestamp,
};
use kg_kit::component::input::{Input, InputEvent, InputState};
use kg_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, ThemeMode, h_flex, v_flex,
};
use kg_ui_shared::approval::{CardStyle, Fill, answers, card_chrome};
use kg_ui_shared::brand::ringed_mark;
use kg_ui_shared::chat::part::model::{Row as ChatRow, RowKind};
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
    ConnectionState, RemoteSession, is_awaiting_approval_error, scope_awaits_approval,
};
use crate::navigation::{RootTab, Route, ThreadTab};
use crate::pairing::{DeviceCredentials, PairingRequest, PairingStatus, short_device_id};
use crate::state::PhoneModel;
use crate::theme::{PhoneThemeId, PhoneThemeSource, ThemeChoice};

const TAP: f32 = 44.0;
const CTA: f32 = 48.0;
const HEADER: f32 = 52.0;
const APPROVAL_POLL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum PairField {
    Uri,
    Label,
}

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
    label_input: Entity<InputState>,
    prompt_input: Entity<InputState>,
    search_input: Entity<InputState>,
    notice: Option<String>,
    answering: Option<(PendingInteractionId, String)>,
    prompt_empty: bool,
    events_task: Option<Task<()>>,
    page_scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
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
        let label_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("Device name");
            input.set_value("iPhone", window, cx);
            input
        });
        let prompt_input = cx.new(|cx| InputState::new(window, cx).placeholder("Message…"));
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in thread"));
        let search_sub =
            cx.subscribe_in(&search_input, window, |this, _, event, _, cx| match event {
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
            });
        let prompt_sub =
            cx.subscribe_in(
                &prompt_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.prompt_empty = this.prompt_input.read(cx).value().trim().is_empty();
                        cx.notify();
                    }
                    InputEvent::PressEnter { shift, .. } if !*shift => {
                        if let Some(id) = this.model.active_thread_id().cloned() {
                            this.send_prompt(id, window, cx);
                        }
                    }
                    _ => {}
                },
            );
        let mut app = Self {
            model: PhoneModel::new(),
            theme_source,
            session: None,
            credentials: None,
            pairing_status: PairingStatus::Idle,
            approval_task: None,
            approval_checking: false,
            uri_input,
            label_input,
            prompt_input,
            search_input,
            notice: None,
            answering: None,
            prompt_empty: true,
            events_task: None,
            page_scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            chat_scroll: ScrollHandle::new(),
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
                    this.model.connection = ConnectionState::Failed(error.to_string());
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
        let request = match PairingRequest::parse(&raw_uri, &raw_label) {
            Ok(request) => request,
            Err(error) => {
                self.pairing_status = PairingStatus::Failed(error.to_string());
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
                    this.pairing_status = PairingStatus::Failed(error.to_string());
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
            loop {
                let result = RemoteSession::connect(credentials.clone()).await;
                let keep = this
                    .update(cx, |this, cx| match result {
                        Ok(session) if scope_awaits_approval(session.scope()) => {
                            session.close();
                            this.approval_checking = false;
                            if !this.pairing_status.is_awaiting_approval() {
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
                            if !this.pairing_status.is_awaiting_approval() {
                                this.pairing_status =
                                    PairingStatus::awaiting_approval(&credentials);
                            }
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            this.approval_checking = false;
                            if this.pairing_status.is_awaiting_approval() {
                                cx.notify();
                                true
                            } else {
                                this.pairing_status = PairingStatus::Failed(error.to_string());
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
                cx.background_executor().timer(APPROVAL_POLL).await;
            }
        }));
    }

    fn check_approval_now(&mut self, cx: &mut Context<Self>) {
        if !self.pairing_status.is_awaiting_approval() || self.approval_checking {
            return;
        }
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
        self.answering = None;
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

    fn paste_pair_field(&mut self, field: PairField, window: &mut Window, cx: &mut Context<Self>) {
        let raw = cx.read_from_clipboard().and_then(|item| item.text());
        match normalize_paste(raw.as_deref()) {
            Some(text) => {
                let input = match field {
                    PairField::Uri => self.uri_input.clone(),
                    PairField::Label => self.label_input.clone(),
                };
                input.update(cx, |state, cx| state.set_value(text, window, cx));
                self.notice = None;
            }
            None => self.notice = Some("Clipboard is empty".into()),
        }
        cx.notify();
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
        self.notice = None;
        self.answering = None;
        self.prompt_empty = true;
        self.model.close_search();
        self.model.ctrl_active = false;
        self.model.navigation.replace_root(Route::Pair);
        self.uri_input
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

    fn handle_client_event(&mut self, event: ClientEvent, cx: &mut Context<Self>) {
        match event {
            ClientEvent::Connected { host_id, .. } => {
                self.model.connection = ConnectionState::Connected { host_id };
                if let Some(session) = &self.session {
                    self.model.apply_snapshot(session.snapshot());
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
                }
            }
            ClientEvent::ThreadEvent { thread_id, event } => {
                let _ = self.model.absorb_event(&thread_id, &event);
            }
            _ => {}
        }
        cx.notify();
    }

    fn open_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        self.notice = None;
        self.answering = None;
        self.model.open_thread(id.clone());
        self.chat_scroll.scroll_to_bottom();
        let Some(session) = self.session.clone() else {
            cx.notify();
            return;
        };
        session.watch_thread(&id);
        session.watch_terminal(&id, None, cx);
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
        let text = self.prompt_input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        self.prompt_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.prompt_empty = true;
        self.chat_scroll.scroll_to_bottom();
        let task = session.dispatch(
            Op::Thread(ThreadOp::Input {
                id,
                terminal: None,
                text,
                attachments: Vec::new(),
            }),
            cx,
        );
        Self::report_error(task, cx);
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
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        self.answering = Some((interaction_id.clone(), option_id.clone()));
        let task = session.answer(thread_id, interaction_id, option_id, cx);
        cx.spawn(async move |this, cx| {
            let error = task.await.err().map(|error| error.to_string());
            _ = this.update(cx, |this, cx| {
                this.answering = None;
                if let Some(error) = error {
                    this.notice = Some(error);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn report_error(task: Task<Result<OpResult, OpError>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                _ = this.update(cx, |this, cx| {
                    this.notice = Some(error.to_string());
                    cx.notify();
                });
            }
        })
        .detach();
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
                    .px(px(8.0))
                    .gap(px(4.0))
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
                            .when(!can_back, |title| title.pl(px(8.0)))
                            .title_ink(cx)
                            .child(title),
                    )
                    .when(on_chat, |bar| bar.child(action)),
            )
            .into_any_element()
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let route = self.model.navigation.current();
        if self.notice.is_none()
            && (matches!(route, Route::Pair | Route::Root(RootTab::Host))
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
                ConnectionState::Failed(reason) => {
                    (Some(Tone::Failed), format!("Connection failed: {reason}"))
                }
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
                "Opening a private Noise IK channel to Kagan Desktop.".to_owned(),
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
                "Pair with Kagan Desktop to see your threads.".to_owned(),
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

    fn render_pair(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = matches!(
            self.pairing_status,
            PairingStatus::Redeeming | PairingStatus::Paired(_)
        );
        let content = match &self.pairing_status {
            PairingStatus::AwaitingApproval { device_id, .. } => {
                self.render_awaiting_approval(&short_device_id(device_id), cx)
            }
            status => {
                let status_row = pair_status_row(status, cx);
                v_flex()
                    .gap(px(16.0))
                    .child(pair_field(
                        "phone-pair-uri",
                        "Pairing link",
                        Input::new(&self.uri_input)
                            .large()
                            .body_ink(cx)
                            .aria_label("Pairing link"),
                        "phone-pair-uri-paste",
                        "Paste pairing link",
                        PairField::Uri,
                        cx,
                    ))
                    .child(pair_field(
                        "phone-pair-label",
                        "Device name",
                        Input::new(&self.label_input)
                            .large()
                            .body_ink(cx)
                            .aria_label("Device name"),
                        "phone-pair-label-paste",
                        "Paste device name",
                        PairField::Label,
                        cx,
                    ))
                    .children(status_row)
                    .child(
                        Button::primary(
                            "phone-pair-submit",
                            if busy { "Pairing…" } else { "Pair & Connect" },
                        )
                        .fill()
                        .h(px(CTA))
                        .when(busy, |button| {
                            button.loading().disabled("Pairing in progress")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.start_pairing(cx))),
                    )
                    .into_any_element()
            }
        };
        let body =
            v_flex()
                .p(px(24.0))
                .gap(px(24.0))
                .child(
                    v_flex()
                        .gap(px(12.0))
                        .items_start()
                        .child(ringed_mark(cx.theme().action, 44.0))
                        .child(div().body_ink(cx).line().dim(cx).child(
                            "Paste the pairing link from Kagan Desktop → Settings → Remote.",
                        )),
                )
                .child(content)
                .child(
                    div()
                        .cap_dim(cx)
                        .text_center()
                        .child("Direct Noise IK · No cloud account"),
                );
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

    fn render_awaiting_approval(&self, device_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let checking = self.approval_checking;
        v_flex()
            .id("phone-pair-awaiting")
            .gap(px(12.0))
            .p(px(16.0))
            .panel(cx)
            .child(
                h_flex()
                    .gap(px(10.0))
                    .items_center()
                    .child(Tone::Busy.mark(cx))
                    .child(
                        div()
                            .body_ink(cx)
                            .strong()
                            .line()
                            .child("Waiting for approval on Kagan Desktop…"),
                    ),
            )
            .child(
                div()
                    .type_caption(cx)
                    .line()
                    .dim(cx)
                    .child(
                        "Open Kagan Desktop → Settings → Remote and click Approve. This screen connects automatically.",
                    ),
            )
            .child(
                v_flex()
                    .gap(px(4.0))
                    .child(div().cap_dim(cx).strong().child("Device ID"))
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .type_caption(cx)
                            .ink(cx)
                            .child(device_id.to_owned()),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(8.0))
                    .child(
                        Button::primary(
                            "phone-pair-check",
                            if checking { "Checking…" } else { "Connect now" },
                        )
                        .fill()
                        .h(px(TAP))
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

    fn host_connection(&self, cx: &mut Context<Self>) -> AnyElement {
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
                        .font_family(cx.theme().mono_font_family.clone())
                        .dim(cx)
                        .ellipsis()
                        .child(creds.host_id.clone()),
                )
                .child(div().cap_dim(cx).ellipsis().child(creds.endpoint.clone()));
        }
        let status = h_flex()
            .id("phone-host-status")
            .min_h(px(64.0))
            .px(px(16.0))
            .py(px(8.0))
            .gap(px(12.0))
            .items_center()
            .child(div().size(px(10.0)).rounded_full().bg(dot))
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

    fn host_appearance(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut mode = Segmented::new("phone-mode", "Mode")
            .full_width()
            .height(52.0);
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

    fn render_host_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut sections = vec![self.host_connection(cx), self.host_appearance(window, cx)];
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
                .child("Companion to Kagan Desktop · Direct Noise IK · No cloud account")
                .into_any_element(),
        );
        v_flex()
            .id("phone-host-tab")
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .id("phone-host-scroll")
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
            .pt(px(4.0))
            .pb(bottom)
            .bg(cx.theme().sidebar)
            .hair_t(cx)
            .children(
                [
                    (RootTab::Threads, IconName::MessagesSquare),
                    (RootTab::Approvals, IconName::ListChecks),
                    (RootTab::Host, IconName::Settings),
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

    fn render_threads(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.model.snapshot.threads.is_empty() && !self.model.connection.is_connected() {
            return self.render_connection_state(cx);
        }
        let rows = self.model.visible_rows();
        if rows.is_empty() {
            return empty_state(
                "phone-threads-empty",
                IconName::MessagesSquare,
                "No threads yet",
                "Threads you start in Kagan Desktop appear here.",
                cx,
            );
        }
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
                        let recent = self.model.thread(&id).map_or_else(String::new, |thread| {
                            recency(thread.latest_attention_at, now)
                        });
                        let tone = indicator_tone(indicator).color(cx);
                        let target = id.clone();
                        thread_row(&id, label, indicator, tone, &recent, cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_thread(target.clone(), cx);
                            }))
                            .into_any_element()
                    }
                }
            }))
            .into_any_element()
    }

    fn render_thread(&self, id: &ThreadId, tab: ThreadTab, cx: &mut Context<Self>) -> AnyElement {
        let pending = self.model.pending_for(id);
        let tabs = h_flex()
            .id("phone-thread-tabs")
            .flex_none()
            .w_full()
            .px(px(8.0))
            .hair_b(cx)
            .children(
                [
                    ThreadTab::Chat,
                    ThreadTab::Terminal,
                    ThreadTab::Changes,
                    ThreadTab::Approvals,
                ]
                .into_iter()
                .map(|item| {
                    let badge = (item == ThreadTab::Approvals && !pending.is_empty())
                        .then_some(pending.len());
                    let id = format!("phone-tab-{}", item.label());
                    underline_tab(id, item.label().into(), item == tab, badge, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.model.navigation.set_thread_tab(item) {
                                cx.notify();
                            }
                        }),
                    )
                }),
            );
        let body = match tab {
            ThreadTab::Chat => self.render_chat(id, cx),
            ThreadTab::Terminal => self.render_terminal(id, cx),
            ThreadTab::Changes => empty_state(
                "phone-changes",
                IconName::FileDiff,
                "Changes stay on desktop",
                "Open this thread in Kagan Desktop to review its file changes.",
                cx,
            ),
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
        let disabled = self.prompt_empty || !self.model.connection.is_connected();
        let reason = if self.model.connection.is_connected() {
            "Write a message first"
        } else {
            "Not connected"
        };
        h_flex()
            .id("phone-chat-composer")
            .flex_none()
            .w_full()
            .items_center()
            .gap(px(8.0))
            .px(px(16.0))
            .py(px(8.0))
            .hair_t(cx)
            .bg(cx.theme().background)
            .child(
                div().grow().child(
                    Input::new(&self.prompt_input)
                        .large()
                        .body_ink(cx)
                        .aria_label("Message"),
                ),
            )
            .child(
                Button::primary("phone-chat-send", "Send")
                    .w(px(76.0))
                    .h(px(TAP))
                    .when(disabled, |button| button.disabled(reason))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.send_prompt(send_id.clone(), window, cx);
                    })),
            )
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
                    v_flex().w_full().p(px(16.0)).gap(px(16.0)).children(
                        transcript
                            .rows
                            .iter()
                            .map(|row| render_chat_row(row, matched == Some(row.id), cx)),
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

    fn approval_card(
        &self,
        asked: &PendingInteraction,
        root: bool,
        standalone: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thread_label = root.then(|| {
            if standalone {
                "Kagan Desktop".to_owned()
            } else {
                self.model
                    .thread(&asked.thread_id)
                    .map_or_else(|| "Thread".to_owned(), |thread| thread.title.clone())
            }
        });
        let busy = self
            .answering
            .as_ref()
            .is_some_and(|(id, _)| id == &asked.id);
        let detail = asked
            .detail
            .as_ref()
            .map(|detail| approval_detail(detail, cx));
        let options = answers(&asked.options, asked.is_permission())
            .into_iter()
            .map(|(option, fill)| {
                let thread_id = (!standalone).then(|| asked.thread_id.clone());
                let interaction_id = asked.id.clone();
                let option_id = option.id.clone();
                let current = self
                    .answering
                    .as_ref()
                    .is_some_and(|(id, picked)| id == &asked.id && picked == &option.id);
                let id = format!("phone-answer-{}-{}", asked.id.0, option.id);
                let button = match fill {
                    Fill::Action => Button::primary(id, option.label.clone()),
                    Fill::Quiet => Button::secondary(id, option.label.clone()),
                };
                button
                    .fill()
                    .h(px(TAP))
                    .when(current, Button::loading)
                    .when(busy, |button| button.disabled("Sending answer…"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.answer_approval(
                            thread_id.clone(),
                            interaction_id.clone(),
                            option_id.clone(),
                            cx,
                        );
                    }))
            });
        let mut card = card_chrome(
            ElementId::Name(format!("phone-approval-{}", asked.id.0).into()),
            CardStyle::Question,
            cx,
        );
        if let Some(thread_label) = thread_label {
            card = card.child(
                h_flex()
                    .gap(px(4.0))
                    .items_center()
                    .child(icon(
                        IconName::MessagesSquare,
                        14.0,
                        cx.theme().muted_foreground,
                    ))
                    .child(div().min_w_0().cap_dim(cx).ellipsis().child(thread_label)),
            );
        }
        card.child(
            div()
                .body_ink(cx)
                .strong()
                .line()
                .child(asked.title.clone()),
        )
        .when_some(detail, gpui::ParentElement::child)
        .when(busy, |card| {
            card.child(div().cap_dim(cx).child("Sending answer…"))
        })
        .child(v_flex().w_full().gap(px(8.0)).children(options))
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
        let cards = pending.iter().map(|asked| {
            let standalone = root
                && self
                    .model
                    .snapshot
                    .standalone_approvals
                    .iter()
                    .any(|item| item.id == asked.id);
            self.approval_card(asked, root, standalone, cx)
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
            Route::Root(RootTab::Host) => self.render_host_tab(window, cx),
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
        .h(px(48.0))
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
        .min_h(px(60.0))
        .px(px(16.0))
        .py(px(8.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .hair_b(cx)
        .hover(move |style| style.bg(hover))
        .ui_observe_as(Facts::button(label.clone()))
        .child(div().size(px(8.0)).rounded_full().flex_none().bg(tone))
        .child(
            v_flex()
                .grow()
                .gap(px(4.0))
                .child(div().type_body(cx).ink(cx).ellipsis().child(label))
                .child(div().type_caption(cx).text_color(meta_color).child(meta)),
        )
        .child(icon(
            IconName::ChevronRight,
            14.0,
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
                .gap(px(4.0))
                .child(
                    div()
                        .type_caption(cx)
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
        .min_h(px(52.0))
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .cursor_pointer()
        .ui_observe_as(tab_facts(accessible, active))
        .child(
            h_flex()
                .items_center()
                .gap(px(4.0))
                .child(icon(glyph, 20.0, ink))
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
        .min_w(px(16.0))
        .h(px(16.0))
        .px(px(4.0))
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
        PairingStatus::Paired(outcome) => (format!("Paired with {}", outcome.host_id), false),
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

fn pair_field(
    id: &'static str,
    label: &'static str,
    input: impl IntoElement,
    paste_id: &'static str,
    paste_name: &'static str,
    field: PairField,
    cx: &mut Context<PhoneApp>,
) -> AnyElement {
    let paste = Button::secondary(paste_id, "Paste")
        .h(px(TAP))
        .accessible_name(paste_name)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.paste_pair_field(field, window, cx);
        }));
    v_flex()
        .id(id)
        .gap(px(8.0))
        .child(div().cap_dim(cx).strong().child(label))
        .child(
            h_flex()
                .w_full()
                .gap(px(8.0))
                .items_center()
                .child(div().grow().child(input))
                .child(paste),
        )
        .into_any_element()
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
        .min_h(px(48.0))
        .px(px(16.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts::button(title))
        .when(retry, |row| {
            row.child(icon(IconName::RotateCw, 14.0, cx.theme().action))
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
                14.0,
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
                .p(px(8.0))
                .rounded(px(8.0))
                .bg(cx.theme().background)
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .ink(cx)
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
        col = col.child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().warning)
                .child(caution.clone()),
        );
    }
    col.into_any_element()
}

fn render_chat_row(row: &ChatRow, matched: bool, cx: &App) -> AnyElement {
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
                    .px(px(12.0))
                    .py(px(8.0))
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
        RowKind::Thought(thought) => v_flex()
            .w_full()
            .gap(px(4.0))
            .child(div().cap_dim(cx).child("Thought"))
            .child(
                div()
                    .body_ink(cx)
                    .line()
                    .dim(cx)
                    .child(thought.text.clone()),
            )
            .into_any_element(),
        RowKind::Work(tool) => h_flex()
            .w_full()
            .items_start()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(12.0))
            .bg(cx.theme().muted)
            .child(icon(IconName::Wrench, 14.0, cx.theme().muted_foreground))
            .child(
                div().grow().type_caption(cx).line().ink(cx).child(
                    tool.call
                        .title
                        .clone()
                        .unwrap_or_else(|| "Tool call".into()),
                ),
            )
            .into_any_element(),
        RowKind::Bundle(members) => {
            summary_row(IconName::Layers, format!("{} steps", members.len()), cx)
        }
        RowKind::Turn(turn) => summary_row(
            IconName::CornerDownRight,
            format!("{} steps", turn.members.len()),
            cx,
        ),
    };
    v_flex()
        .id(ElementId::Name(format!("phone-row-{}", row.id).into()))
        .w_full()
        .when(matched, |el| {
            el.p(px(8.0))
                .rounded(px(12.0))
                .bg(cx.theme().action.opacity(0.16))
        })
        .child(inner)
        .into_any_element()
}

fn summary_row(glyph: IconName, label: String, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .gap(px(8.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(12.0))
        .bg(cx.theme().muted)
        .child(icon(glyph, 14.0, cx.theme().muted_foreground))
        .child(div().cap_dim(cx).child(label))
        .into_any_element()
}

fn status_word(indicator: ThreadIndicator) -> &'static str {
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

fn recency(at: Timestamp, now: i64) -> String {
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
