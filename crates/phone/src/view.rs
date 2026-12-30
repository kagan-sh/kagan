use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, Focusable as _, Font,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, canvas,
    div, px,
};
use kg_client::ClientEvent;
use kg_domain::{Op, OpResult, Order, PendingInteraction, Role, ThreadId, ThreadOp};
use kg_kit::component::input::{Input, InputEvent, InputState};
use kg_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use kg_ui_shared::approval::{CardStyle, card_chrome};
use kg_ui_shared::chat::part::model::{Row, RowKind};
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::chat::search::{BarState, render_bar};
use kg_ui_shared::client::UiClient as _;
use kg_ui_shared::design::{Button, IconButton, SpaceStep, space};
use kg_ui_shared::terminal::render::{GridRenderer, TerminalPaint};
use kg_ui_shared::terminal::soft_keys::{SoftKey, soft_keybar};
use kg_ui_shared::terminal::{cell_size_from, dimensions};
use kg_ui_shared::theme::{Tone, TypeScale as _, radius, type_mono};
use kg_ui_shared::thread_list::Kind as ListKind;
use kg_ui_shared::thread_list::view::indicator_tone;
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use crate::client::{ConnectionState, RemoteSession};
use crate::navigation::{RootTab, Route, ThreadTab};
use crate::pairing::{DeviceCredentials, PairingRequest, PairingStatus};
use crate::state::PhoneModel;
use crate::theme::{PhoneThemeId, PhoneThemeSource, ThemeChoice};
use kg_kit::component::ThemeMode;

pub struct PhoneApp {
    model: PhoneModel,
    theme_source: Option<PhoneThemeSource>,
    session: Option<RemoteSession>,
    pairing_status: PairingStatus,
    uri_input: Entity<InputState>,
    label_input: Entity<InputState>,
    prompt_input: Entity<InputState>,
    search_input: Entity<InputState>,
    notice: Option<String>,
    events_task: Option<Task<()>>,
    _search_sub: Subscription,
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
        let mut app = Self {
            model: PhoneModel::new(),
            theme_source,
            session: None,
            pairing_status: PairingStatus::Idle,
            uri_input,
            label_input,
            prompt_input,
            search_input,
            notice: None,
            events_task: None,
            _search_sub: search_sub,
        };
        if let Some(credentials) = initial {
            app.connect_credentials(credentials, cx);
        }
        app
    }

    fn apply_theme_selection(
        &mut self,
        id: PhoneThemeId,
        choice: ThemeChoice,
        cx: &mut Context<Self>,
    ) {
        self.model.set_theme(id, choice);
        let mode = choice.resolve(ThemeMode::Dark);
        if let Some(source) = &self.theme_source {
            source.apply(id, mode, cx);
        }
        cx.notify();
    }

    #[must_use]
    pub fn model(&self) -> &PhoneModel {
        &self.model
    }

    pub fn connect_credentials(&mut self, credentials: DeviceCredentials, cx: &mut Context<Self>) {
        self.model.connection = ConnectionState::Connecting;
        self.notice = None;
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
        self.pairing_status = PairingStatus::Redeeming;
        self.model.connection = ConnectionState::Connecting;
        cx.spawn(async move |this, cx| {
            let result = RemoteSession::pair_and_connect(request).await;
            _ = this.update(cx, |this, cx| match result {
                Ok(session) => this.attach_session(session, cx),
                Err(error) => {
                    let message = error.to_string();
                    this.pairing_status = PairingStatus::Failed(message.clone());
                    this.model.connection = ConnectionState::Failed(message);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn attach_session(&mut self, session: RemoteSession, cx: &mut Context<Self>) {
        if let Some(previous) = self.session.take() {
            previous.close();
        }
        let host_id = session.credentials().host_id.clone();
        self.model.apply_snapshot(session.snapshot());
        self.model.connection = ConnectionState::Connected { host_id };
        self.model
            .navigation
            .replace_root(Route::Root(RootTab::Threads));
        let mut stream = session.events();
        self.session = Some(session);
        self.events_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = stream.recv().await {
                let alive = this
                    .update(cx, |this, cx| this.handle_client_event(event, cx))
                    .is_ok();
                if !alive {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn disconnect_host(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session.take() {
            session.close();
        }
        self.events_task = None;
        self.model.connection = ConnectionState::Disconnected;
        self.pairing_status = PairingStatus::Idle;
        self.model.navigation.replace_root(Route::Pair);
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
            ClientEvent::Terminal { .. }
            | ClientEvent::ScreenDirty { .. }
            | ClientEvent::Lagged { .. }
            | ClientEvent::StreamLagged { .. }
            | ClientEvent::Notification(_)
            | ClientEvent::Preference { .. }
            | ClientEvent::Waiting { .. } => {}
        }
        cx.notify();
    }

    fn open_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        self.model.open_thread(id.clone());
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
        cx.spawn(async move |this, cx| {
            if let Ok(OpResult::Events(events)) = load.await {
                _ = this.update(cx, |this, cx| {
                    this.model.seed_events(&id, &events);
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
            .update(cx, |input, cx| input.set_value("", window, cx));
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
        session
            .dispatch(
                Op::Thread(ThreadOp::Input {
                    id,
                    terminal: None,
                    text: bytes,
                    attachments: Vec::new(),
                }),
                cx,
            )
            .detach();
        cx.notify();
    }

    fn answer_approval(
        &mut self,
        thread_id: Option<ThreadId>,
        interaction_id: kg_domain::PendingInteractionId,
        option_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let task = session.answer(thread_id, interaction_id, option_id, cx);
        Self::report_error(task, cx);
    }

    fn report_error(task: Task<Result<OpResult, kg_domain::OpError>>, cx: &mut Context<Self>) {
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

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let can_back = self.model.navigation.can_go_back();
        let title: SharedString = match self.model.navigation.current() {
            Route::Pair => "Connect to host".into(),
            Route::Threads => "Threads".into(),
            Route::Root(tab) => tab.label().into(),
            Route::NewThread => "New thread".into(),
            Route::Thread { id, .. } => self
                .model
                .thread(id)
                .map_or_else(|| id.0.clone(), |thread| thread.title.clone())
                .into(),
        };
        let on_chat = matches!(
            self.model.navigation.current(),
            Route::Thread {
                tab: ThreadTab::Chat,
                ..
            }
        );
        let tone = if self.model.connection.is_connected() {
            Tone::Done
        } else {
            Tone::Busy
        };
        h_flex()
            .id("phone-header")
            .ui_container()
            .flex_none()
            .h(px(48.0))
            .px(px(space(SpaceStep::Md, cx)))
            .gap(px(space(SpaceStep::Sm, cx)))
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(can_back, |bar| {
                bar.child(
                    IconButton::new("phone-back", IconName::ChevronLeft, "Back").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.model.go_back();
                            cx.notify();
                        }),
                    ),
                )
            })
            .when(
                !matches!(self.model.navigation.current(), Route::Pair),
                |bar| bar.child(tone.mark(cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .type_title(cx)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(title),
            )
            .when(on_chat, |bar| {
                bar.child(
                    IconButton::new("phone-chat-find", IconName::Search, "Find in thread")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.model.search_open {
                                this.model.close_search();
                            } else {
                                this.model.open_search();
                                let focus = this.search_input.read(cx).focus_handle(cx);
                                window.focus(&focus, cx);
                            }
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn render_pair(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = match &self.pairing_status {
            PairingStatus::Idle => None,
            PairingStatus::Redeeming => Some("Pairing with host…".to_owned()),
            PairingStatus::Paired(outcome) => Some(format!("Paired with {}", outcome.host_id)),
            PairingStatus::Failed(message) => Some(message.clone()),
        };
        let busy = matches!(self.pairing_status, PairingStatus::Redeeming);
        v_flex()
            .id("phone-pair")
            .flex_1()
            .p(px(space(SpaceStep::Lg, cx)))
            .gap(px(space(SpaceStep::Md, cx)))
            .child(
                div()
                    .type_body(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("Paste the pairing URI from kagan on your computer."),
            )
            .child(Input::new(&self.uri_input).small())
            .child(Input::new(&self.label_input).small())
            .child(
                Button::primary("phone-pair-submit", "Pair & Connect")
                    .when(busy, |button| button.disabled("Pairing in progress"))
                    .on_click(cx.listener(|this, _, _, cx| this.start_pairing(cx))),
            )
            .child(
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("Companion to Kagan Desktop · Direct Noise IK · No cloud account"),
            )
            .child(self.render_theme_picker(cx))
            .when_some(status, |col, text| {
                col.child(
                    div()
                        .id("phone-pair-status")
                        .ui_observe_as(Facts::label("Pairing status", text.clone()))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(text),
                )
            })
            .into_any_element()
    }

    fn render_theme_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let active_id = self.model.theme_id;
        let active_choice = self.model.theme_choice;
        let mode_row = h_flex().gap(px(space(SpaceStep::Xs, cx))).children(
            [
                (ThemeChoice::Dark, "Dark"),
                (ThemeChoice::Light, "Light"),
                (ThemeChoice::System, "System"),
            ]
            .into_iter()
            .map(|(choice, label)| {
                selectable_pill(
                    format!("phone-mode-{label}"),
                    label,
                    choice == active_choice,
                    true,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_theme_selection(this.model.theme_id, choice, cx);
                }))
            }),
        );
        let themes =
            v_flex()
                .gap(px(space(SpaceStep::Xs, cx)))
                .children(PhoneThemeId::ALL.into_iter().map(|id| {
                    let selected = id == active_id;
                    let swatch = kg_ui_shared::theme::palette::token_color(
                        id.palette(self.model.theme_choice.resolve(ThemeMode::Dark))
                            .accent,
                    );
                    h_flex()
                        .id(ElementId::Name(
                            format!("phone-theme-{}", id.label()).into(),
                        ))
                        .min_h(px(46.0))
                        .px(px(space(SpaceStep::Md, cx)))
                        .py(px(space(SpaceStep::Sm, cx)))
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(if selected {
                            cx.theme().action
                        } else {
                            cx.theme().border
                        })
                        .bg(if selected {
                            cx.theme().list_active
                        } else {
                            cx.theme().muted
                        })
                        .cursor_pointer()
                        .items_center()
                        .justify_between()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_theme_selection(id, this.model.theme_choice, cx);
                        }))
                        .child(
                            h_flex()
                                .gap(px(space(SpaceStep::Sm, cx)))
                                .items_center()
                                .child(div().size(px(12.0)).rounded_full().bg(swatch))
                                .child(
                                    div()
                                        .type_body(cx)
                                        .text_color(cx.theme().foreground)
                                        .child(id.label()),
                                ),
                        )
                        .when(selected, |row| {
                            row.child(
                                div()
                                    .type_caption(cx)
                                    .text_color(cx.theme().action)
                                    .child("Active"),
                            )
                        })
                }));
        v_flex()
            .id("phone-theme-picker")
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("Appearance"),
            )
            .child(mode_row)
            .child(themes)
            .into_any_element()
    }

    fn render_host_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let paired_info = self.session.as_ref().map(|session| {
            let creds = session.credentials();
            format!("{} · {}", creds.endpoint, creds.host_id)
        });
        v_flex()
            .id("phone-host-tab")
            .flex_1()
            .p(px(space(SpaceStep::Lg, cx)))
            .gap(px(space(SpaceStep::Md, cx)))
            .when_some(paired_info, |col, info| {
                col.child(
                    v_flex()
                        .p(px(space(SpaceStep::Md, cx)))
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .rounded(px(12.0))
                        .bg(cx.theme().muted)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child("Connected host"),
                        )
                        .child(
                            div()
                                .type_caption(cx)
                                .text_color(cx.theme().foreground)
                                .child(info),
                        ),
                )
            })
            .child(
                div()
                    .type_body(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("Companion to Kagan Desktop. Worktrees, SQLite, and plugins stay on your computer."),
            )
            .child(self.render_theme_picker(cx))
            .child(
                h_flex()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(
                        Button::secondary("phone-pair-another", "Pair another host").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.model.navigation.push(Route::Pair);
                                cx.notify();
                            }),
                        ),
                    )
                    .when(self.session.is_some(), |row| {
                        row.child(
                            Button::secondary("phone-disconnect-host", "Disconnect").on_click(
                                cx.listener(|this, _, _, cx| this.disconnect_host(cx)),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let active = self.model.active_root_tab().unwrap_or(RootTab::Threads);
        let pending_count = self.model.snapshot.pending_interactions.len()
            + self.model.snapshot.standalone_approvals.len();
        h_flex()
            .id("phone-tab-bar")
            .flex_none()
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .children(
                [RootTab::Threads, RootTab::Approvals, RootTab::Host]
                    .into_iter()
                    .map(|tab| {
                        let label = if tab == RootTab::Approvals && pending_count > 0 {
                            format!("{} ({pending_count})", tab.label())
                        } else {
                            tab.label().to_owned()
                        };
                        selectable_pill(
                            format!("phone-root-{}", tab.label()),
                            label,
                            tab == active,
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.model.navigation.replace_root(Route::Root(tab));
                            cx.notify();
                        }))
                    }),
            )
            .into_any_element()
    }

    fn render_threads(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.model.visible_rows();
        if rows.is_empty() {
            return div()
                .id("phone-threads-empty")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .child("No threads yet")
                .into_any_element();
        }
        v_flex()
            .id("phone-threads")
            .flex_1()
            .min_h_0()
            .overflow_y_hidden()
            .p(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .children(rows.into_iter().map(|row| match row.kind {
                ListKind::Project { id, open, .. } => {
                    let icon = if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    };
                    h_flex()
                        .id(ElementId::Name(format!("phone-project-{}", id.0).into()))
                        .px(px(space(SpaceStep::Sm, cx)))
                        .py(px(space(SpaceStep::Xs, cx)))
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .items_center()
                        .cursor_pointer()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.model.toggle_project(id.clone());
                            cx.notify();
                        }))
                        .child(kg_kit::component::Icon::new(icon).xsmall())
                        .child(row.label)
                        .into_any_element()
                }
                ListKind::Thread { id, indicator, .. } => {
                    let tone = indicator_tone(indicator);
                    h_flex()
                        .id(ElementId::Name(format!("phone-thread-{}", id.0).into()))
                        .px(px(space(SpaceStep::Md, cx)))
                        .py(px(space(SpaceStep::Sm, cx)))
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .rounded(px(radius(cx)))
                        .bg(cx.theme().muted)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_thread(id.clone(), cx);
                        }))
                        .child(tone.mark(cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .type_body(cx)
                                .text_color(cx.theme().foreground)
                                .child(row.label),
                        )
                        .into_any_element()
                }
            }))
            .into_any_element()
    }

    fn render_thread(&self, id: &ThreadId, tab: ThreadTab, cx: &mut Context<Self>) -> AnyElement {
        let pending = self.model.pending_for(id);
        let tabs = h_flex()
            .id("phone-thread-tabs")
            .flex_none()
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .border_b_1()
            .border_color(cx.theme().border)
            .children(
                [
                    ThreadTab::Chat,
                    ThreadTab::Terminal,
                    ThreadTab::Changes,
                    ThreadTab::Approvals,
                ]
                .into_iter()
                .map(|item| {
                    let active = item == tab;
                    let label = if item == ThreadTab::Approvals && !pending.is_empty() {
                        format!("{} ({})", item.label(), pending.len())
                    } else {
                        item.label().to_owned()
                    };
                    div()
                        .id(ElementId::Name(
                            format!("phone-tab-{}", item.label()).into(),
                        ))
                        .px(px(space(SpaceStep::Sm, cx)))
                        .py(px(space(SpaceStep::Xs, cx)))
                        .rounded(px(radius(cx)))
                        .cursor_pointer()
                        .type_caption(cx)
                        .when(active, |el| {
                            el.bg(cx.theme().list_active)
                                .text_color(cx.theme().foreground)
                        })
                        .when(!active, |el| el.text_color(cx.theme().muted_foreground))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.model.navigation.set_thread_tab(item) {
                                cx.notify();
                            }
                        }))
                        .child(label)
                }),
            );
        let body = match tab {
            ThreadTab::Chat => self.render_chat(id, cx),
            ThreadTab::Terminal => self.render_terminal(id, cx),
            ThreadTab::Changes => div()
                .p(px(space(SpaceStep::Md, cx)))
                .text_color(cx.theme().muted_foreground)
                .child("Changes review")
                .into_any_element(),
            ThreadTab::Approvals => Self::render_approvals(&pending, cx),
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .child(tabs)
            .child(body)
            .into_any_element()
    }

    fn render_chat(&self, id: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let search_bar = self.model.search_open.then(|| {
            let state = BarState {
                input: &self.search_input,
                query_empty: self.model.search_query.trim().is_empty(),
                total: self.model.search_matches().len(),
                current: self.model.search_current(),
                loading: false,
            };
            let prev = cx.weak_entity();
            let next = cx.weak_entity();
            let close = cx.weak_entity();
            render_bar(
                state,
                move |_, cx| {
                    _ = prev.update(cx, |this, cx| {
                        let _ = this.model.step_search(Step::Previous);
                        cx.notify();
                    });
                },
                move |_, cx| {
                    _ = next.update(cx, |this, cx| {
                        let _ = this.model.step_search(Step::Next);
                        cx.notify();
                    });
                },
                move |_, cx| {
                    _ = close.update(cx, |this, cx| {
                        this.model.close_search();
                        cx.notify();
                    });
                },
                cx,
            )
        });
        let matched_id = self.model.current_match().map(|matched| matched.row_id);
        let rows: Vec<AnyElement> = self.model.transcript(id).map_or_default(|transcript| {
            transcript
                .rows
                .iter()
                .map(|row| render_chat_row(row, matched_id == Some(row.id), cx))
                .collect()
        });
        let send_id = id.clone();
        v_flex()
            .id("phone-chat")
            .flex_1()
            .min_h_0()
            .when_some(search_bar, gpui::ParentElement::child)
            .child(
                v_flex()
                    .id("phone-chat-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_hidden()
                    .p(px(space(SpaceStep::Sm, cx)))
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .children(rows),
            )
            .child(
                h_flex()
                    .id("phone-chat-composer")
                    .flex_none()
                    .p(px(space(SpaceStep::Sm, cx)))
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(div().flex_1().child(Input::new(&self.prompt_input).small()))
                    .child(
                        Button::primary("phone-chat-send", "Send").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.send_prompt(send_id.clone(), window, cx);
                            },
                        )),
                    ),
            )
            .into_any_element()
    }

    fn render_terminal(&self, id: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let grid = self
            .session
            .as_ref()
            .and_then(|session| session.grid(id, None));
        let key_id = id.clone();
        let weak = cx.weak_entity();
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
                        let mut renderer = GridRenderer::default();
                        renderer.paint(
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
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .child("No terminal screen")
                .into_any_element(),
        };
        v_flex()
            .id("phone-terminal")
            .flex_1()
            .min_h_0()
            .child(div().flex_1().min_h_0().child(view))
            .child(soft_keybar(
                self.model.ctrl_active,
                move |key, cx| {
                    _ = weak.update(cx, |this, cx| this.send_soft_key(key_id.clone(), key, cx));
                },
                cx,
            ))
            .into_any_element()
    }

    fn render_approvals(pending: &[PendingInteraction], cx: &mut Context<Self>) -> AnyElement {
        if pending.is_empty() {
            return div()
                .id("phone-approvals-empty")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .child("No pending approvals")
                .into_any_element();
        }
        v_flex()
            .id("phone-approvals")
            .flex_1()
            .p(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Sm, cx)))
            .children(pending.iter().map(|asked| {
                let id = ElementId::Name(format!("phone-approval-{}", asked.id.0).into());
                let buttons = asked.options.iter().map(|option| {
                    let thread_id = Some(asked.thread_id.clone());
                    let interaction_id = asked.id.clone();
                    let option_id = option.id.clone();
                    Button::secondary(
                        format!("phone-answer-{}-{}", asked.id.0, option.id),
                        option.label.clone(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.answer_approval(
                            thread_id.clone(),
                            interaction_id.clone(),
                            option_id.clone(),
                            cx,
                        );
                    }))
                });
                let detail_block = asked.detail.as_ref().map(|detail| {
                    v_flex()
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .when_some(detail.command.clone(), |col, cmd| {
                            col.child(
                                div()
                                    .p(px(space(SpaceStep::Xs, cx)))
                                    .rounded(px(radius(cx)))
                                    .bg(cx.theme().background)
                                    .type_caption(cx)
                                    .text_color(cx.theme().foreground)
                                    .child(cmd),
                            )
                        })
                        .when_some(detail.path.clone(), |col, path| {
                            col.child(
                                div()
                                    .type_caption(cx)
                                    .text_color(cx.theme().muted_foreground)
                                    .child(path),
                            )
                        })
                        .when_some(detail.caution.clone(), |col, caution| {
                            col.child(
                                div()
                                    .type_caption(cx)
                                    .text_color(cx.theme().warning)
                                    .child(caution),
                            )
                        })
                });
                card_chrome(id, CardStyle::Question, cx)
                    .child(
                        div()
                            .type_body(cx)
                            .text_color(cx.theme().foreground)
                            .child(asked.title.clone()),
                    )
                    .when_some(detail_block, gpui::ParentElement::child)
                    .child(h_flex().gap(px(space(SpaceStep::Xs, cx))).children(buttons))
                    .into_any_element()
            }))
            .into_any_element()
    }
}

impl Render for PhoneApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let window_insets = window.insets();
        let insets = window_insets.safe_area;
        let bottom_inset = insets.bottom.max(window_insets.ime.bottom);
        let on_pair = matches!(self.model.navigation.current(), Route::Pair);
        let banner = self
            .notice
            .clone()
            .or_else(|| (!on_pair).then(|| self.model.connection.banner()).flatten());
        let show_tabs = self.model.active_root_tab().is_some();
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
                Self::render_approvals(&all, cx)
            }
            Route::Root(RootTab::Host) => self.render_host_tab(cx),
            Route::Thread { id, tab } => self.render_thread(&id, tab, cx),
        };
        v_flex()
            .id("phone-root")
            .size_full()
            .pt(insets.top)
            .pb(bottom_inset)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_header(cx))
            .when_some(banner, |root, text| {
                root.child(
                    div()
                        .id("phone-banner")
                        .flex_none()
                        .px(px(space(SpaceStep::Md, cx)))
                        .py(px(space(SpaceStep::Xs, cx)))
                        .bg(cx.theme().muted)
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(text),
                )
            })
            .child(body)
            .when(show_tabs, |root| root.child(self.render_tab_bar(cx)))
    }
}

fn selectable_pill(
    id: String,
    label: impl Into<SharedString>,
    selected: bool,
    bordered: bool,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(ElementId::Name(id.into()))
        .flex_1()
        .py(px(space(
            if bordered {
                SpaceStep::Xs
            } else {
                SpaceStep::Sm
            },
            cx,
        )))
        .rounded(px(radius(cx)))
        .when(bordered, |el| el.border_1().border_color(cx.theme().border))
        .text_center()
        .cursor_pointer()
        .type_caption(cx)
        .when(selected, |el| {
            el.bg(cx.theme().list_active)
                .text_color(cx.theme().foreground)
        })
        .when(!selected, |el| el.text_color(cx.theme().muted_foreground))
        .child(label.into())
}

fn render_chat_row(row: &Row, matched: bool, cx: &App) -> AnyElement {
    let (speaker, text) = match &row.kind {
        RowKind::Message { role, text, .. } => (
            match role {
                Role::User => "You",
                Role::Agent => "Agent",
            },
            text.clone(),
        ),
        RowKind::Notice(text) => ("Notice", SharedString::from(text.clone())),
        RowKind::Thought(thought) => ("Thought", SharedString::from(thought.text.clone())),
        RowKind::Work(tool) => (
            "Work",
            SharedString::from(
                tool.call
                    .title
                    .clone()
                    .unwrap_or_else(|| "Tool call".into()),
            ),
        ),
        RowKind::Bundle(members) => (
            "Bundle",
            SharedString::from(format!("{} steps", members.len())),
        ),
        RowKind::Turn(turn) => (
            "Turn",
            SharedString::from(format!("{} steps", turn.members.len())),
        ),
    };
    v_flex()
        .id(ElementId::Name(format!("phone-row-{}", row.id).into()))
        .p(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(radius(cx)))
        .when(matched, |el| el.bg(cx.theme().list_active))
        .when(!matched, |el| el.bg(cx.theme().muted))
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(speaker),
        )
        .child(
            div()
                .type_body(cx)
                .text_color(cx.theme().foreground)
                .child(text),
        )
        .into_any_element()
}
