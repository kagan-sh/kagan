use crate::theme::TypeScale as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Context, DismissEvent, ElementId, Entity,
    Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use kg_core::{Color, Workspace};
use kg_domain::{Op, Project, ProjectId, Thread, ThreadId, ThreadNotify, ThreadOp};
use kg_plugins::RunCommand;

use super::controls::{
    MenuKey, bound_keys, bound_strokes, control, dispatch, menu_item, menu_item_with_keys,
    menu_popup, reported, state_mark, tip,
};
use super::sidebar::{parent_suffixes, project_name};
use super::{
    AddProject, ArchiveThread, CopyThreadId, Kagan, MoveThread, NewThread, RenameThread,
    SaveDiagnostics, StartAgain, StopThread, ThreadActions, TogglePinned,
};
use crate::design::Empty;
use crate::terminal::TerminalView;
use crate::theme::terminal_color;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// A menu is as tall as its rows; past the window's own inset it scrolls rather than reaching off.
fn menu_cap(window: &Window) -> gpui_kit::Pixels {
    window.viewport_size().height - px(2. * crate::design::fixed::PAGE_INSET)
}

pub(in crate::kagan) fn ended_text(id: &ThreadId, cx: &gpui_kit::App) -> String {
    let workspace = Workspace::global(cx);
    let workspace = workspace.read(cx);
    let mut line = workspace
        .end_line(id)
        .unwrap_or_else(|| "The program is not running.".to_owned());
    if let Some(note) = workspace.screen_note(id) {
        line.push(' ');
        line.push_str(note);
    }
    line
}

#[derive(Default)]
pub(super) struct TitleState {
    pub(super) menu: Option<(Entity<PopupMenu>, Subscription)>,
    pub(super) rename: Option<Entity<InputState>>,
    pub(super) rename_watch: Option<Subscription>,
}

#[derive(Clone)]
pub(super) enum ThreadPick {
    Pin,
    Notify(ThreadNotify),
    Archive,
    Rename,
    Move(ProjectId),
    CopyId,
    NewAutomation,
    SaveDiagnostics,
}

const NOTIFY_CHOICES: [(ThreadNotify, &str, &str); 4] = [
    (ThreadNotify::Default, "thread-notify-default", "Default"),
    (ThreadNotify::All, "thread-notify-all", "All"),
    (
        ThreadNotify::Asks,
        "thread-notify-asks",
        "Only when it asks me",
    ),
    (ThreadNotify::Muted, "thread-notify-muted", "Muted"),
];

// The title bar and a sidebar row show the same menu. `tail` adds items after Rename.
pub(super) fn thread_menu(
    thread: &Thread,
    projects: &[Project],
    on_pick: impl Fn(ThreadPick, &mut Window, &mut App) + Clone + 'static,
    tail: impl FnOnce(PopupMenu) -> PopupMenu + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    let pin = if thread.pinned { "Unpin" } else { "Pin" };
    let notify = thread.notify;
    let current = thread.project_id.clone();
    let projects = projects.to_vec();
    let max_height = menu_cap(window);
    PopupMenu::build(window, cx, move |menu, window, cx| {
        let height = crate::theme::row_height(cx);
        let gap = crate::theme::space(crate::theme::SpaceStep::Lg, cx);
        let no_key = MenuKey::new(&[], cx);
        let menu = menu.scrollable(true).max_h(max_height);
        let on_notify = on_pick.clone();
        let on_move = on_pick.clone();
        let item = move |pick: ThreadPick, id: &'static str, label: &'static str, key: MenuKey| {
            let on_pick = on_pick.clone();
            PopupMenuItem::element(move |_, _| {
                menu_item_with_keys(id, label, key.clone(), height, gap)
            })
            .on_click(move |_, window, cx| on_pick(pick.clone(), window, cx))
        };
        let move_rows = move_picks(projects, current, move |project, window, cx| {
            on_move(ThreadPick::Move(project), window, cx);
        });
        let menu = menu
            .item(item(
                ThreadPick::Pin,
                "thread-pin",
                pin,
                MenuKey::new(&bound_strokes(&TogglePinned, cx), cx),
            ))
            .item(item(
                ThreadPick::Archive,
                "thread-archive",
                "Archive",
                MenuKey::new(&bound_strokes(&ArchiveThread, cx), cx),
            ))
            .item(item(
                ThreadPick::Rename,
                "thread-rename",
                "Rename…",
                MenuKey::new(&bound_strokes(&RenameThread, cx), cx),
            ))
            .item(item(
                ThreadPick::CopyId,
                "thread-copy-id",
                "Copy thread ID",
                MenuKey::new(&bound_strokes(&CopyThreadId, cx), cx),
            ))
            .separator();
        // The groups are rows of this one menu, so a reader and the keyboard reach every entry
        // without opening a submenu.
        let menu = move_rows(
            menu_group(menu, "thread-menu-move", "Move to project", height),
            window,
            cx,
        );
        // The title names the level in force, so no row carries a check the kit would scroll to.
        let level = NOTIFY_CHOICES
            .iter()
            .find(|(level, ..)| *level == notify)
            .map_or("Default", |(_, _, label)| label);
        let menu = menu_group(
            menu.separator(),
            "thread-menu-notify",
            &format!("Notifications · {level}"),
            height,
        );
        let menu = NOTIFY_CHOICES
            .into_iter()
            .fold(menu, |menu, (level, id, label)| {
                let on_pick = on_notify.clone();
                let key = no_key.clone();
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        menu_item_with_keys(id, label, key.clone(), height, gap)
                    })
                    .on_click(move |_, window, cx| {
                        on_pick(ThreadPick::Notify(level), window, cx);
                    }),
                )
            });
        tail(menu)
            .separator()
            .item(item(
                ThreadPick::NewAutomation,
                "thread-new-automation",
                "New automation…",
                MenuKey::new(&[], cx),
            ))
            .item(item(
                ThreadPick::SaveDiagnostics,
                "save-diagnostics",
                "Save diagnostics",
                MenuKey::new(&[], cx),
            ))
    })
}

// The project rows a move offers, shared by the thread menu and the action's own menu.
fn move_picks(
    projects: Vec<Project>,
    current: ProjectId,
    on_pick: impl Fn(ProjectId, &mut Window, &mut App) + Clone + 'static,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let suffixes = parent_suffixes(&projects);
    move |menu, _, _| {
        if projects.iter().all(|project| project.id == current) {
            return menu.item(PopupMenuItem::label("Add a project to move threads"));
        }
        projects
            .iter()
            .filter(|project| project.id != current)
            .fold(menu, |menu, project| {
                let on_pick = on_pick.clone();
                let target = project.id.clone();
                let label = project_name(&projects, &suffixes, &project.id);
                menu.item(
                    move_row(format!("thread-move-{}", project.id.0), label)
                        .on_click(move |_, window, cx| on_pick(target.clone(), window, cx)),
                )
            })
    }
}

// One project in a move list: its whole name in the tooltip, cut to the menu's width, so a menu
// clamped at the window's edge still ellipsizes rather than slicing a name.
fn move_row(id: String, label: String) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        let tip = label.clone();
        control(
            ElementId::Name(id.clone().into()),
            Facts {
                role: Role::MenuItem,
                ..Facts::button(label.clone())
            },
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
                .child(
                    div()
                        .id(ElementId::Name(format!("{id}-label").into()))
                        .max_w(px(crate::design::fixed::MOVE_NAME))
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                        .child(label.clone())
                        .ui_container(),
                ),
        )
        .w_full()
    })
}

// A group's title row: it names the choices under it and the keyboard walks past it. Its text is
// cut to the menu's width, with the whole name in the tooltip, so a long title cannot run out of
// the card or the window.
fn menu_group(menu: PopupMenu, id: &'static str, name: &str, height: f32) -> PopupMenu {
    let shown = SharedString::from(name);
    menu.item(
        PopupMenuItem::element(move |_, cx| {
            let tip = shown.clone();
            control(
                ElementId::Name(id.into()),
                Facts::label(shown.clone(), shown.clone()),
                h_flex()
                    .w_full()
                    .h(px(height))
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .id(ElementId::Name(format!("{id}-label").into()))
                            .max_w(px(crate::design::fixed::MENU_LABEL))
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                    .build(window, cx)
                            })
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(shown.clone()),
                    ),
            )
        })
        .disabled(true),
    )
}

impl Kagan {
    pub(super) fn shown_open_thread(&self, cx: &App) -> Option<Thread> {
        let id = self.shown_thread(cx)?;
        let thread = self.record(&id, cx)?.clone();
        thread.archived_at.is_none().then_some(thread)
    }

    pub(super) fn open_thread_actions(
        &mut self,
        _: &ThreadActions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.title.menu.is_some() {
            return;
        }
        // Settings covers the terminal, so a thread only has a menu when it is visibly shown.
        let Some(thread) = self.shown_open_thread(cx) else {
            self.say("Open a thread first.", cx);
            return;
        };
        self.sidebar
            .update(cx, |sidebar, _| sidebar.close_row_menu());
        let kagan = cx.entity().downgrade();
        let id = thread.id.clone();
        let focus = self.focus.clone();
        let projects = self.sidebar.read(cx).listing.projects.clone();
        let plugin_commands = super::header::menu(cx);
        let menu = thread_menu(
            &thread,
            &projects,
            move |pick, window, cx| {
                _ = kagan.update(cx, |kagan, cx| kagan.thread_pick(&id, pick, window, cx));
            },
            move |menu| {
                plugin_commands
                    .into_iter()
                    .fold(menu.action_context(focus), |menu, command| {
                        let run = RunCommand::new(command.plugin.clone(), command.id.clone());
                        let row = super::header::menu_id_for(&command.plugin, &command.id);
                        let title = command.title;
                        menu.separator().menu_element(Box::new(run), move |_, _| {
                            control(
                                row.clone(),
                                Facts {
                                    role: Role::MenuItem,
                                    ..Facts::button(title.clone())
                                },
                                title.clone(),
                            )
                        })
                    })
            },
            window,
            cx,
        );
        self.show_title_menu(menu, window, cx);
    }

    pub(super) fn open_move_menu(
        &mut self,
        _: &MoveThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.shown_open_thread(cx) else {
            self.say("Open a thread first.", cx);
            return;
        };
        self.open_move_menu_for(&thread, window, cx);
    }

    pub(super) fn open_move_menu_for(
        &mut self,
        thread: &Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_thread_menus(cx);
        let projects = self.sidebar.read(cx).listing.projects.clone();
        let kagan = cx.entity().downgrade();
        let id = thread.id.clone();
        let picks = move_picks(
            projects,
            thread.project_id.clone(),
            move |project, _window, cx| {
                _ = kagan.update(cx, |kagan, cx| kagan.move_thread(&id, project, cx));
            },
        );
        // The list opens at the window's edge, away from the row it names, so its first row says
        // which thread it moves.
        let heading = format!("Move “{}” to…", thread.title);
        let height = crate::theme::row_height(cx);
        let max_height = menu_cap(window);
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            picks(
                menu_group(
                    menu.scrollable(true).max_h(max_height),
                    "thread-move-heading",
                    &heading,
                    height,
                ),
                window,
                cx,
            )
        });
        self.show_title_menu(menu, window, cx);
    }

    fn show_title_menu(
        &mut self,
        menu: Entity<PopupMenu>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_thread_actions(window, cx);
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.title.menu = Some((menu, dismiss));
        cx.notify();
    }

    pub(super) fn dismiss_thread_menus(&mut self, cx: &mut Context<Self>) {
        self.title.menu = None;
        self.sidebar
            .update(cx, |sidebar, _| sidebar.close_row_menu());
    }

    pub(super) fn close_thread_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.menu = None;
        self.focus_work(window, cx);
        cx.notify();
    }

    pub(super) fn begin_rename(
        &mut self,
        _: &RenameThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.shown_open_thread(cx) else {
            self.say("Open a thread first.", cx);
            return;
        };
        self.dismiss_thread_menus(cx);
        let title = thread.title.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        input.update(cx, |input, cx| input.select_all(window, cx));
        let watch = cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.commit_rename(input, window, cx),
                InputEvent::Blur => {
                    cx.spawn(async move |this, cx| {
                        _ = this.update(cx, Kagan::cancel_rename);
                    })
                    .detach();
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        window.focus(&input.focus_handle(cx), cx);
        self.title.rename = Some(input);
        self.title.rename_watch = Some(watch);
        cx.notify();
    }

    fn commit_rename(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.shown_thread(cx) else {
            return;
        };
        let title = input.read(cx).value().to_string();
        self.title.rename = None;
        self.focus_work(window, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            _ = this.update(cx, |this, _| this.title.rename_watch = None);
        })
        .detach();
        self.run_then(
            Op::Thread(ThreadOp::Rename { id, title }),
            cx,
            |this, result, _, cx| {
                this.note = match result {
                    Ok(_) => None,
                    Err(error) => Some(format!("Could not rename the thread: {error}").into()),
                };
                cx.notify();
            },
        );
    }

    pub(super) fn close_rename(&mut self) {
        self.title.rename = None;
        self.title.rename_watch = None;
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.title.rename.is_none() {
            return;
        }
        self.close_rename();
        cx.notify();
    }

    fn cancel_rename_to_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.title.rename.is_none() {
            return;
        }
        self.close_rename();
        self.focus_work(window, cx);
        cx.notify();
    }

    // A click on the title does not start a rename.
    pub(super) fn title_line(&self, thread: &Thread, cx: &mut Context<Self>) -> AnyElement {
        let Some(input) = &self.title.rename else {
            let title = div()
                .id("thread-title")
                .ui_container()
                .flex_initial()
                .min_w_0()
                .text_ellipsis()
                .type_body(cx)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(thread.title.clone());
            if thread.notify != ThreadNotify::Muted {
                return title.into_any_element();
            }
            return h_flex()
                .flex_initial()
                .min_w_0()
                .gap_1()
                .child(title)
                .child(state_mark(
                    "title-muted".into(),
                    gpui_kit::assets::IconName::BellMinus,
                    "Notifications muted",
                    cx,
                ))
                .into_any_element();
        };
        div()
            .id("thread-title-input")
            .flex_1()
            .min_w_0()
            .key_context("ThreadTitle")
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.cancel_rename_to_terminal(window, cx);
            }))
            .ui_observe_as(Facts::input("Thread title", input, cx))
            .child(Input::new(input).text_size(gpui_kit::px(crate::theme::type_body(cx))))
            .into_any_element()
    }

    fn actions_trigger(&self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = super::tab_stop(window, cx, "thread-actions-focus");
        div()
            .relative()
            .child(reported(
                "thread-actions-trigger",
                Facts {
                    focus: Some(focus.clone()),
                    ..Facts::button("Thread actions")
                },
                Button::new("thread-actions-control")
                    .small()
                    .ghost()
                    .icon(gpui_kit::assets::IconName::Ellipsis)
                    .accessibility_label("Thread actions")
                    .tooltip(tip("Thread actions", &ThreadActions, cx))
                    .text_color(super::header::ink(&focus, window, cx))
                    .track_focus(&focus)
                    .on_click(dispatch(ThreadActions)),
            ))
            .when_some(self.title.menu.as_ref(), |wrap, (menu, _)| {
                wrap.child(menu_popup(
                    menu,
                    "thread-menu-layer",
                    "popup-menu",
                    "Thread actions",
                ))
            })
    }

    fn ended_notice(id: &ThreadId, archived: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let line = ended_text(id, cx);
        let recovery = Workspace::global(cx).read(cx).recovery(id);
        // Offered only where the new-thread screen can run in the folder, by the same test.
        let reusable = crate::kagan::start::Reuse::of(id, cx).is_some();
        let tip = line.clone();
        h_flex()
            .id("ended")
            .w_full()
            .bg(crate::design::terminal_ground(cx))
            .gap_2()
            .px_4()
            .h_9()
            .type_body(cx)
            // The bar sits on the terminal's own dark ground in both modes, so it reads in the
            // terminal's ink rather than the window's.
            .text_color(terminal_color(Color::Foreground, cx))
            .ui_observe_as(Facts::label("Ended", line.clone()))
            // The exit sentence is short enough to read whole beside the steps, and the tooltip
            // keeps the whole line for the one that is not.
            .child(
                div()
                    .id("ended-text")
                    .min_w_0()
                    .flex_1()
                    .text_ellipsis()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(line)
                    .ui_container(),
            )
            .when(!archived, |row| {
                row.child(control(
                    "start-again",
                    Facts::button("Start again"),
                    Button::new("start-again-button")
                        .small()
                        .primary()
                        .label("Start again")
                        .on_click(dispatch(StartAgain)),
                ))
            })
            .when(reusable, |row| {
                let thread = id.clone();
                row.child(control(
                    "new-thread-here",
                    Facts::button("New thread here…"),
                    Button::new("new-thread-here-button")
                        .small()
                        .outline()
                        .label("New thread here…")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.new_thread_here(&thread, window, cx);
                        })),
                ))
            })
            // Saving the diagnostics is the rare step, so it waits behind the bar's own menu and
            // appears only after a failure, where it can help.
            .when(recovery, |row| {
                row.child(control(
                    "ended-more",
                    Facts::button("More actions"),
                    Button::new("ended-more-button")
                        .small()
                        .ghost()
                        .icon(gpui_kit::assets::IconName::Ellipsis)
                        .accessibility_label("More actions")
                        .tooltip("More actions")
                        .dropdown_menu(|menu, _, _| {
                            menu.item(
                                PopupMenuItem::element(|_, _| {
                                    menu_item("save-diagnostics-ended", "Save diagnostics")
                                })
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(SaveDiagnostics), cx);
                                }),
                            )
                        }),
                ))
            })
    }

    pub(super) fn thread_controls(
        &self,
        thread: &Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let archived = thread.archived_at.is_some();
        let live = thread.status.running();
        let turn = Workspace::global(cx)
            .read(cx)
            .thread(&thread.id)
            .is_some_and(|thread| thread.read(cx).busy());
        // A chat's Stop ends its turn, so it has nothing to do between turns. A terminal program is
        // stopped whatever its pty title says, so that control stays live while it runs.
        let off = thread.link == kg_domain::Link::Acp && !turn;
        // The mark names the program the thread runs: a chat stops its agent, a terminal stops its
        // program.
        let stop = if thread.link == kg_domain::Link::Acp {
            "Stop agent"
        } else {
            "Stop"
        };
        h_flex()
            .gap_2()
            .children(super::header::buttons(window, cx))
            .when(live, |header| {
                let tip = super::controls::tip(stop, &StopThread, cx);
                let focus = super::tab_stop(window, cx, "stop-focus");
                let ink = (!off).then(|| super::header::ink(&focus, window, cx));
                header.child(reported(
                    "stop",
                    Facts {
                        disabled: off,
                        focus: Some(focus.clone()),
                        ..Facts::button(stop)
                    },
                    Button::new("stop-button")
                        .small()
                        .ghost()
                        .label(stop)
                        .disabled(off)
                        .tooltip(tip)
                        .when_some(ink, gpui_kit::Styled::text_color)
                        .track_focus(&focus)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.stop(&StopThread, window, cx)),
                        ),
                ))
            })
            .when(!archived, |header| {
                header.child(self.actions_trigger(window, cx))
            })
            .when(archived, |header| {
                let focus = super::tab_stop(window, cx, "restore-focus");
                header.child(reported(
                    "restore",
                    Facts {
                        focus: Some(focus.clone()),
                        ..Facts::button("Restore")
                    },
                    Button::new("restore-button")
                        .small()
                        .ghost()
                        .label("Restore")
                        .track_focus(&focus)
                        .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx))),
                ))
            })
            .into_any_element()
    }

    pub(super) fn render_thread(
        &self,
        view: &Entity<TerminalView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = view.read(cx).thread().clone();
        let Some(thread) = self.record(&id, cx).cloned() else {
            return Self::missing_thread();
        };
        let archived = thread.archived_at.is_some();
        let live = thread.status.running();
        // The terminal stays on screen after its program ends, so the last output stays readable.
        let strip = self.render_strip(cx);
        let ended = (!live).then(|| Self::ended_notice(&id, archived, cx));
        v_flex()
            .size_full()
            .children(strip)
            .child(div().flex_1().min_h_0().child(view.clone()))
            .children(ended)
            .into_any_element()
    }

    pub(super) fn render_chat(
        &self,
        view: &Entity<super::chat::ChatView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = view.read(cx).thread().clone();
        if self.record(&id, cx).is_none() {
            return Self::missing_thread();
        }
        let strip = self.render_strip(cx);
        let body = self.replaced_body(kg_domain::Slot::Chat, window, cx);
        let chat = view.update(cx, |view, cx| view.render_with(body, window, cx));
        v_flex()
            .size_full()
            .children(strip)
            .child(div().flex_1().min_h_0().child(chat))
            .into_any_element()
    }

    pub(super) fn render_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let guide = super::setup_guide::panel(self, cx);
        let actions = guide.is_none().then(|| {
            h_flex()
                .gap_2()
                .child(control(
                    "new-personal-thread",
                    Facts::button("New Personal thread"),
                    Button::new("new-personal-thread-button")
                        .primary()
                        .label("New Personal thread")
                        .child(welcome_keycap(
                            "welcome-new-keycap",
                            &NewThread,
                            cx.theme().primary_foreground,
                            cx,
                        ))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_personal_thread(window, cx);
                        })),
                ))
                .child(control(
                    "welcome-add-project",
                    Facts::button("Add project…"),
                    Button::new("welcome-add-project-button")
                        .ghost()
                        .label("Add project…")
                        .child(welcome_keycap(
                            "welcome-add-keycap",
                            &AddProject,
                            cx.theme().muted_foreground,
                            cx,
                        ))
                        .on_click(dispatch(AddProject)),
                ))
        });
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .pb(gpui_kit::px(80.))
            .gap_3()
            .child(
                div()
                    .id("welcome-mark")
                    .ui_container()
                    .mb_2()
                    .child(crate::brand::ringed_mark(
                        cx.theme()
                            .foreground
                            .opacity(crate::theme::fixed::MARK_FADE),
                        crate::design::fixed::WELCOME_MARK,
                    )),
            )
            .child(
                crate::design::display_serif(cx)
                    .id("welcome-title")
                    .ui_container()
                    .child("Run your agent in a thread"),
            )
            .children(actions)
            .child(super::commands::welcome_hints(cx))
            .children(guide)
            .into_any_element()
    }

    fn missing_thread() -> AnyElement {
        Empty::new(
            "thread-missing",
            "This thread is gone.",
            "Its folder or thread file was removed.",
            gpui_kit::assets::IconName::FileX,
        )
        .page()
        .into_any_element()
    }
}

fn welcome_keycap(
    id: &'static str,
    action: &dyn Action,
    color: gpui_kit::Hsla,
    cx: &App,
) -> impl IntoElement {
    let text = bound_keys(action, cx);
    div()
        .id(id)
        .ui_container()
        .aria_label(SharedString::from(text.clone()))
        .text_color(color)
        .child(text)
}
