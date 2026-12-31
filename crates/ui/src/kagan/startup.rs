#[cfg(feature = "desktop")]
use super::Plugins;
use super::{Changes, Kagan, Layout, window::release_window};
use super::{
    activity, attention, chat, details, layout, picker, review, settings, sidebar, surface,
};
use crate::kagan::actions::TITLE;
use crate::kagan::activity::state::Strip;
use crate::kagan::archived::state::Page;
#[cfg(feature = "desktop")]
use crate::kagan::browser::state::Browser;
use crate::kagan::screen::state::Shown;
use crate::kagan::settings::state::SettingsState;
use crate::kagan::shown::state::TitleState;
use crate::kagan::start::state::StartState;
use crate::kagan::surface::state::SlotState;
use crate::kagan::tabs::state::Tabs;
use crate::kagan::toast::state::Toasts;
use std::collections::BTreeSet;

use crate::updater::Updater;
use gpui::{AnyElement, AppContext as _, Context, Entity, Subscription, Task, Window};
use kg_core::WorkspaceEvent;
use kg_domain::ProjectId;
use kg_kit::component::input::{InputEvent, InputState};
use kg_kit::component::resizable::{ResizablePanelEvent, ResizableState};

use crate::HostClient;
use crate::ui_observe::FrameBounds;

fn subscribe(
    picker: &Entity<picker::Picker>,
    columns: &Entity<ResizableState>,
    prefs: &Entity<settings::state::Prefs>,
    sidebar: &Entity<sidebar::state::Sidebar>,
    archived: &Entity<Page>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Subscription> {
    // A chord's first key draws in the activity strip; redraw when pending input changes.
    let mut last_pending: Vec<gpui::Keystroke> = Vec::new();
    let mut subscriptions = Vec::from(listen(picker, columns, window, cx));
    subscriptions.extend(settings::watch(prefs, cx));
    subscriptions.extend(watch_sidebar(sidebar, window, cx));
    subscriptions.extend([
        cx.observe_in(&attention::global(cx), window, |this, _, window, cx| {
            this.announce_questions(window, cx);
            cx.notify();
        }),
        cx.observe(archived, |_, _, cx| cx.notify()),
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_open_views(cx);
            }
        }),
        crate::theme::watch_system(window, cx),
        crate::kagan::font::theme_paint(cx),
        crate::kagan::font::theme_notice(cx),
        activity::watch(cx),
        cx.observe_pending_input(window, move |_, window, cx| {
            let pending = window
                .pending_input_keystrokes()
                .map_or_else(Vec::new, <[gpui::Keystroke]>::to_vec);
            if pending != last_pending {
                last_pending = pending;
                cx.notify();
            }
        }),
        cx.on_release(release_window),
    ]);
    subscriptions
}

impl Kagan {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| picker::Picker::new(window, cx));
        let columns = cx.new(|_| ResizableState::default());
        let prefs = settings::state(cx);
        let frame = FrameBounds::default();
        picker.update(cx, |picker, _| picker.frame = frame.clone());
        let archived = cx.new(|cx| Page::new(window, cx));
        let sidebar = cx.new(|cx| {
            let listing = HostClient::global(cx).sidebar(cx);
            crate::kagan::sidebar::state::Sidebar::new(listing, cx)
        });
        let subscriptions = subscribe(&picker, &columns, &prefs, &sidebar, &archived, window, cx);
        let mut this = Self {
            frame,
            start: StartState::default(),
            screen: crate::kagan::screen::state::Screen::new(),
            terminal_font_size: kg_domain::prefs::TERMINAL_FONT_DEFAULT,
            terminal_font_epoch: 0,
            window_title: TITLE.to_owned(),
            sidebar,
            picker,
            questions: attention::global(cx),
            note: None,
            prompt_notice: None,
            chats: Vec::new(),
            focus: cx.focus_handle(),
            center_focus: cx.focus_handle(),
            header_first: None,
            header_group: cx.focus_handle(),
            surface_close_focus: cx.focus_handle().tab_stop(true),
            slots: SlotState::default(),
            typing: false,
            quiet: Task::ready(()),
            on_screen: BTreeSet::new(),
            announced: BTreeSet::new(),
            typed_watch: None,
            changes: Changes::new(),
            details: cx.new(|_| details::Details::default()),
            tabs: Tabs::new(None),
            review_drafts: review::Drafts::default(),
            agent_annotations: review::AgentAnnotations::default(),
            #[cfg(feature = "desktop")]
            plugins: Plugins::new(window, cx),
            right: crate::kagan::right::state::Sidebar::new(cx),
            layout: Layout::default(),
            viewport: window.viewport_size().width,
            prefs,
            panes: layout::Panes {
                left: true,
                right: true,
            },
            left_overlay_focus: cx.focus_handle().tab_stop(true),
            start_on_load: None,
            settings: SettingsState::new(window, cx),
            settling: false,
            columns,
            window: window.window_handle(),
            title: TitleState::default(),
            open_thread: None,
            archived,
            #[cfg(feature = "desktop")]
            browser: Browser::new(window, cx),
            #[cfg(feature = "desktop")]
            panel_snapshots: std::collections::HashMap::new(),
            #[cfg(feature = "desktop")]
            link_menu: None,
            _subscriptions: subscriptions,
            setup_replay: false,
            agent_scan: None,
            toasts: Toasts::new(cx.focus_handle()),
            activity: Strip::new(cx),
            commands: None,
            focus_row_on_paint: None,
            return_row: None,
            focus_panel_on_paint: None,
            focus_card_on_paint: None,
            focus_walk: None,
        };
        this.started(window, cx);
        this
    }

    fn started(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start.title = Some(
            cx.new(|cx| InputState::new(window, cx).placeholder("Name this thread (optional)")),
        );
        if let Some(title) = self.start.title.clone() {
            self.start.title_watch =
                Some(
                    cx.subscribe_in(&title, window, |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.start_thread(
                                crate::kagan::PersonAction::from_input_event(event),
                                window,
                                cx,
                            );
                        }
                    }),
                );
        }
        self.start.branch_focus = Some(cx.focus_handle().tab_stop(true));
        self.start.segments_focus = Some(cx.focus_handle().tab_stop(false));
        self.start.form_focus = Some(cx.focus_handle().tab_stop(false));
        self.start.project_focus = Some(cx.focus_handle().tab_stop(true));
        self.toasts.watch(window, cx);
        self.load_settings(cx);
        self.activity
            .update_state(&Updater::global(cx).read(cx).state());
        self.refresh(window, cx);
        self.show_newest(window, cx);
    }

    pub(super) fn show_newest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let newest = self.listed(cx).next().map(|thread| thread.id.clone());
        match newest {
            Some(newest) => {
                let row = crate::kagan::sidebar::state::thread_row(&newest);
                self.select(newest, window, cx);
                // The keyboard starts on the row, a named control, not in a program: a reader has
                // an anchor, and a stray keystroke cannot reach a shell. Enter opens the thread.
                // The row exists only after the sidebar has drawn, so the frame places it.
                if super::ask_form::global(cx).read(cx).card.is_none() {
                    self.focus_row_on_paint = Some(row);
                }
            }
            // With no thread, the list is the named control that is always drawn.
            None => self.focus_threads_icon(window, cx),
        }
    }

    // The shown thread's row when the sidebar has one, else the chosen or first row, else the list.
    pub(super) fn focus_shown_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.sidebar_target(cx) {
            Some(id) => self
                .sidebar
                .update(cx, |sidebar, cx| sidebar.reveal_row(&id, window, cx)),
            None => self.focus_the_list(window, cx),
        }
    }

    fn focus_the_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.sidebar.read(cx).focus().clone();
        window.focus(&focus, cx);
    }

    pub(super) fn left_side(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let shows = self.shows(cx);
        let tool = surface::tool_region(self, window, cx);
        let footer = surface::footer_region(self, window, cx);
        let banner = self.needs_banner(cx);
        let activity = self.activity_strip(window, cx);
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar::list(
                sidebar,
                &shows,
                None,
                tool,
                sidebar::Shell {
                    banner,
                    activity,
                    footer,
                },
                window,
                cx,
            )
        })
    }

    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_busy(cx);
        let approvals = HostClient::global(cx).approvals(cx).len();
        if self.in_settings() && approvals > self.settings.approvals {
            self.settings.scroll.scroll_to_top_of_item(0);
        }
        self.settings.approvals = approvals;
        self.announce_questions(window, cx);
        let client = HostClient::global(cx);
        let snapshot = client.snapshot(cx);
        let records = &snapshot.threads;
        #[cfg(feature = "desktop")]
        {
            let live: BTreeSet<_> = records
                .iter()
                .filter(|thread| thread.archived_at.is_none())
                .map(|thread| thread.id.clone())
                .collect();
            self.browser.retain_threads(&live, cx);
        }
        let archived = sidebar::archived_count(records);
        let listing = kg_domain::Sidebar::new(
            snapshot.projects.clone(),
            snapshot.sections.clone(),
            snapshot.threads.clone(),
        );
        self.sidebar
            .update(cx, |sidebar, _| sidebar.replace(listing, archived));
        chat::draft::retain(
            &records.iter().map(|thread| thread.id.clone()).collect(),
            cx,
        );
        self.note_shown(cx);
        crate::kagan::setup_guide::reconcile_setup_guide(self, cx);
        if matches!(self.screen.shown(), Shown::Nothing) {
            crate::kagan::setup_guide::scan_agents(self, cx);
        }
        // A shown thread that was deleted leaves no terminal to hold the keyboard, so the window does.
        let listed = |id: &ProjectId| self.sidebar.read(cx).project(id).is_some();
        let gone = match self.screen.shown() {
            Shown::Thread(view) => self.record(view.read(cx).thread(), cx).is_none(),
            Shown::Chat(view) => self.record(view.read(cx).thread(), cx).is_none(),
            Shown::Start(id) => !listed(id),
            Shown::Nothing => false,
        };
        if self.sidebar.read(cx).chosen().is_some_and(|id| !listed(id)) {
            self.sidebar.update(cx, |sidebar, _| sidebar.choose(None));
        }
        if gone {
            self.cancel_build_start();
            self.show_work(Shown::Nothing, window, cx);
            self.dismiss_thread_menus(cx);
            window.focus(&self.focus, cx);
        }
        self.watch_plugins(window, cx);
        if self.shows_archived() {
            self.load_retired(cx);
        }
        #[cfg(feature = "desktop")]
        self.refresh_plugins(cx);
        self.shown_changed(window, cx);
        cx.notify();
    }
}

fn watch_sidebar(
    sidebar: &Entity<crate::kagan::sidebar::state::Sidebar>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> [Subscription; 2] {
    [
        cx.observe(sidebar, |_, _, cx| cx.notify()),
        cx.subscribe_in(
            sidebar,
            window,
            |this, _, event: &crate::kagan::sidebar::state::Event, window, cx| {
                this.sidebar_event(event, window, cx);
            },
        ),
    ]
}

fn listen(
    picker: &Entity<picker::Picker>,
    columns: &Entity<ResizableState>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> [Subscription; 5] {
    let events =
        HostClient::global(cx).subscribe_workspace_in(window, cx, |this, event, window, cx| {
            match event {
                WorkspaceEvent::Changed => {
                    this.refresh(window, cx);
                    this.load_settings(cx);
                    this.refresh_open_views(cx);
                }
                WorkspaceEvent::Event { event, .. } => {
                    this.sidebar
                        .update(cx, |sidebar, _| sidebar.invalidate_indicators());
                    if this.shown_thread(cx).as_ref() == Some(&event.thread_id)
                        && crate::kagan::changes::event_refreshes_views(&event.kind)
                    {
                        this.refresh_closed_changes(cx);
                        this.refresh_event_views(cx);
                    }
                    if this.saw_turn(event, cx) {
                        cx.notify();
                    }
                }
                WorkspaceEvent::Waiting(id) => {
                    this.sidebar
                        .update(cx, |sidebar, _| sidebar.invalidate_indicators());
                    this.saw_needs(id, cx);
                    this.waited(id, window, cx);
                }
                WorkspaceEvent::Finished(id) => {
                    this.sidebar
                        .update(cx, |sidebar, _| sidebar.invalidate_indicators());
                    if this.shown_thread(cx).as_ref() == Some(id) {
                        this.refresh_open_views(cx);
                        this.refresh_closed_changes(cx);
                    }
                    this.waited(id, window, cx);
                }
                WorkspaceEvent::AutomationPaused(name, reason) => {
                    this.activity
                        .automation_paused(name, reason, super::activity::now());
                    cx.notify();
                }
                WorkspaceEvent::Screen(id, _) => {
                    if this.shown_thread(cx).as_ref() == Some(id) {
                        this.refresh_local_link(cx);
                        this.refresh_closed_changes(cx);
                        this.refresh_event_views(cx);
                    }
                }
                WorkspaceEvent::Open
                | WorkspaceEvent::Settings
                | WorkspaceEvent::SettingsPlugins
                | WorkspaceEvent::Skills
                | WorkspaceEvent::ProjectSettings(..)
                | WorkspaceEvent::Automations(..)
                | WorkspaceEvent::NewPlugin
                | WorkspaceEvent::NewSkill
                | WorkspaceEvent::Window(_)
                | WorkspaceEvent::Notice(..)
                | WorkspaceEvent::NotifyTest
                | WorkspaceEvent::Queue(..) => {}
            }
        });
    [
        events,
        cx.subscribe_in(
            picker,
            window,
            |this, _, event: &picker::Start, window, cx| {
                this.start_thread(
                    crate::kagan::PersonAction::from_picker_start(event),
                    window,
                    cx,
                );
            },
        ),
        cx.subscribe_in(
            picker,
            window,
            |this, _, event: &picker::Close, window, cx| {
                this.escape_start(
                    crate::kagan::PersonAction::from_picker_close(event),
                    window,
                    cx,
                );
            },
        ),
        cx.observe_in(picker, window, |this, picker, window, cx| {
            // The two cards would stack over the fold, so the programs' card dismisses the
            // branch menu it was opened over.
            if picker.read(cx).list_open() && this.branch_menu_open() {
                this.close_branch_menu(window, cx);
            }
            if this.start_on_load.is_some() && picker.read(cx).command(cx).is_ok() {
                this.start_on_load = None;
                this.start(window, cx);
            }
            cx.notify();
        }),
        cx.subscribe(columns, |this, _, _: &ResizablePanelEvent, cx| {
            crate::kagan::layout::panels::resized(this, cx);
        }),
    ]
}
