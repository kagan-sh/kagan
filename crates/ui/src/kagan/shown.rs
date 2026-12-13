use crate::theme::TypeScale as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, Anchor, AnyElement, App, AppContext as _, Context, DismissEvent, Edges, ElementId,
    Entity, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    anchored, deferred, div, px,
};
use kg_core::{Color, Workspace};
use kg_domain::{Op, Thread, ThreadId, ThreadNotify, ThreadOp};
use kg_plugins::RunCommand;

use super::controls::{
    MenuKey, bound_keys, bound_strokes, control, dispatch, menu_item, menu_item_with_keys,
    menu_popup, reported, state_mark, tip,
};
use super::sidebar::{project_name, thread_row};
use super::{
    AddProject, ArchiveThread, CopyThreadId, Kagan, MoveThread, NewThread, RenameThread,
    SaveDiagnostics, StartAgain, StopThread, ThreadActions, TogglePinned,
};
use crate::design::{
    Empty, IconButton, SpaceScale as _, SpaceStep, fixed, geometry::review, space,
};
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
    pub(super) move_card: Option<MoveCard>,
    pub(super) rename: Option<Entity<InputState>>,
    pub(super) rename_watch: Option<Subscription>,
}

// The one Move to project card: a search over every project, then each as a row. It opens
// from the thread menu, a sidebar row's menu and the MoveThread shortcut alike.
pub(super) struct MoveCard {
    thread: ThreadId,
    title: String,
    picker: crate::kagan::project_picker::ProjectPicker,
    // The control the keyboard goes back to on close; `None` hands it to the terminal.
    back: Option<FocusHandle>,
}

#[derive(Clone)]
pub(super) enum ThreadPick {
    Pin,
    Notify(ThreadNotify),
    Archive,
    Rename,
    OpenMove,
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
    on_pick: impl Fn(ThreadPick, &mut Window, &mut App) + Clone + 'static,
    tail: impl FnOnce(PopupMenu) -> PopupMenu + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    let pin = if thread.pinned { "Unpin" } else { "Pin" };
    let notify = thread.notify;
    let max_height = menu_cap(window);
    PopupMenu::build(window, cx, move |menu, _window, cx| {
        let height = crate::theme::row_height(cx);
        let gap = crate::theme::space(crate::theme::SpaceStep::Lg, cx);
        let no_key = MenuKey::new(&[], cx);
        let menu = menu.scrollable(true).max_h(max_height);
        let on_notify = on_pick.clone();
        let item = move |pick: ThreadPick, id: &'static str, label: &'static str, key: MenuKey| {
            let on_pick = on_pick.clone();
            PopupMenuItem::element(move |_, _| {
                menu_item_with_keys(id, label, key.clone(), height, gap)
            })
            .on_click(move |_, window, cx| on_pick(pick.clone(), window, cx))
        };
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
            .separator()
            // One row, because the card it opens is the destination list: sixteen projects in a
            // menu is a scroll with no way to type a name.
            .item(item(
                ThreadPick::OpenMove,
                "thread-menu-move",
                "Move to project…",
                MenuKey::new(&bound_strokes(&MoveThread, cx), cx),
            ));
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
        let plugin_commands = super::header::menu(cx);
        let menu = thread_menu(
            &thread,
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
        let back = self.move_card_return(thread, window, cx);
        self.dismiss_thread_menus(cx);
        let projects = self.sidebar.read(cx).listing.projects.clone();
        let current = thread.project_id.clone();
        let thread_id = thread.id.clone();
        let thread_title = thread.title.clone();
        let picker = crate::kagan::project_picker::ProjectPicker::new(
            projects,
            current,
            window,
            cx,
            |this, event, window, cx| match event {
                InputEvent::Change => this.move_card_search(cx),
                InputEvent::PressEnter { .. } => this.move_card_pick(window, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        picker.card.focus(window, cx);
        self.title.move_card = Some(MoveCard {
            thread: thread_id,
            title: thread_title,
            picker,
            back,
        });
        cx.notify();
    }

    // The control that had the keyboard when the card opened, read before any menu that opened it
    // is dismissed: the row whose menu or shortcut opened it, else the focus as it stood. A menu
    // from the title bar gives no control back, so Escape hands the keyboard to the terminal.
    fn move_card_return(&self, thread: &Thread, window: &Window, cx: &App) -> Option<FocusHandle> {
        if self.title.menu.is_some() {
            return None;
        }
        let sidebar = self.sidebar.read(cx);
        if sidebar.holds_row(&thread.id, window, cx) {
            return sidebar.row_focus(&thread_row(&thread.id)).cloned();
        }
        window.focused(cx)
    }

    // The card's field changed: a query narrows the destinations, and the cursor starts at the
    // first row it leaves.
    fn move_card_search(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.title.move_card.as_mut() else {
            return;
        };
        card.picker.apply_query(cx);
        cx.notify();
    }

    fn move_card_cursor(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(card) = self.title.move_card.as_mut() else {
            return;
        };
        let len = card.picker.card.search.matches.len();
        if len == 0 {
            return;
        }
        let footer = len;
        let cursor = card.picker.card.search.cursor.min(footer);
        let next = (cursor.cast_signed() + step)
            .clamp(0, footer.cast_signed())
            .cast_unsigned();
        card.picker.card.search.cursor = next;
        card.picker.card.scroll.scroll_to_item(next);
        cx.notify();
    }

    // Enter and a click both take the row under the cursor, or the row the person clicked.
    // Picking the project the thread is already in closes the card as a no-op.
    fn move_card_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.title.move_card.as_ref() else {
            return;
        };
        if card.picker.card.search.cursor == card.picker.card.search.matches.len() {
            self.close_move_card(window, cx);
            cx.dispatch_action(&AddProject);
            return;
        }
        let Some(project) = card.picker.selected() else {
            return;
        };
        if project == card.picker.current {
            self.close_move_card(window, cx);
            return;
        }
        let id = card.thread.clone();
        self.close_move_card(window, cx);
        self.move_thread(&id, project, cx);
    }

    fn move_card_click(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.title.move_card.as_mut() {
            // The footer row sits after the project rows; a click on it adds a project.
            if index == card.picker.card.search.matches.len() {
                self.close_move_card(window, cx);
                cx.dispatch_action(&AddProject);
                return;
            }
            card.picker.card.search.cursor = index;
        }
        self.move_card_pick(window, cx);
    }

    // Escape and a press outside the card close it and hand the keyboard back to the control the
    // person opened it from; with none to return to, the keyboard goes to the terminal.
    pub(super) fn close_move_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.title.move_card.take() else {
            return;
        };
        match card.back {
            Some(back) => window.focus(&back, cx),
            None => self.focus_work(window, cx),
        }
        cx.notify();
    }

    // The project rows of the card: the matches the query leaves, the cursor's row marked, and a
    // line when nothing matches. The current project keeps a check; picking it is a no-op.
    fn move_card_rows(card: &MoveCard, cx: &mut Context<Self>) -> AnyElement {
        let cursor = card.picker.card.search.cursor;
        let mut rows: Vec<AnyElement> = card
            .picker
            .card
            .search
            .matches
            .iter()
            .enumerate()
            .map(|(index, project)| {
                let label = project_name(&card.picker.projects, &card.picker.suffixes, &project.id);
                let title = div()
                    .id(ElementId::Name(
                        format!("thread-move-{}-label", project.id.0).into(),
                    ))
                    .ui_container()
                    .max_w(px(crate::design::fixed::MOVE_NAME))
                    .min_w_0()
                    .text_ellipsis()
                    .child(label.clone());
                let current = project.id == card.picker.current;
                let mark = current.then(|| {
                    div()
                        .ui_container()
                        .child(
                            Icon::new(IconName::Check)
                                .xsmall()
                                .text_color(cx.theme().foreground),
                        )
                        .into_any_element()
                });
                let row =
                    crate::design::Row::new(format!("thread-move-{}-row", project.id.0), title)
                        .selected(index == cursor)
                        .trailing(crate::design::choice::slot(mark))
                        .build(cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.move_card_click(index, window, cx);
                        }));
                control(
                    ElementId::Name(format!("thread-move-{}", project.id.0).into()),
                    Facts {
                        selected: Some(index == cursor),
                        ..Facts::button(label)
                    },
                    row,
                )
                .into_any_element()
            })
            .collect();
        if rows.is_empty() {
            rows = vec![crate::design::popover::empty_row(
                "thread-move-empty",
                "Projects",
                empty_projects(&card.picker.card.search.query),
                cx,
            )];
        } else {
            let footer = index_of_add(&card.picker);
            let selected = cursor == footer;
            rows.push(add_footer(footer, selected, cx));
        }
        crate::design::popover::scrolled_list(
            "thread-move-rows",
            &card.picker.card.scroll,
            px(crate::design::ROW_ONE_LINE * 8.),
            rows,
            cx.theme().popover,
            cx,
        )
        .into_any_element()
    }

    fn move_card_current(here: &str, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let pad = px(crate::theme::space(crate::theme::SpaceStep::Sm, cx));
        control(
            ElementId::Name("thread-move-current".into()),
            Facts::label("This thread is here", here.to_owned()),
            h_flex()
                .w_full()
                .h(px(crate::design::ROW_ONE_LINE))
                .flex_shrink_0()
                .items_center()
                .gap(pad)
                .px(pad)
                .ui_container()
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .text_color(muted)
                        .child(here.to_owned()),
                )
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(muted)
                        .child("This thread is here"),
                )
                .child(
                    Icon::new(IconName::Check)
                        .with_size(px(crate::theme::type_body(cx)))
                        .text_color(muted),
                ),
        )
        .into_any_element()
    }

    // The card, drawn where the thread menu is drawn: its right edge on the trigger's, under it.
    #[expect(
        clippy::too_many_lines,
        reason = "the move card's one element tree with its heading, search and rows"
    )]
    fn move_card_element(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(card) = self.title.move_card.as_ref() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let rows = Self::move_card_rows(card, cx);
        let here = project_name(
            &card.picker.projects,
            &card.picker.suffixes,
            &card.picker.current,
        );
        let current = Self::move_card_current(&here, cx);
        let heading = format!("Move “{}” to…", card.title);
        let tip = card.title.clone();
        let card = crate::design::popover::card(
            "thread-move-card",
            crate::design::popover::Width::At(crate::design::popover::NARROW),
            cx,
        )
        .ui_container()
        .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
        .capture_key_down(
            cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                use crate::kagan::search::CardAction;
                if event.keystroke.key.as_str() == "tab" {
                    this.move_card_cursor(1, cx);
                    cx.stop_propagation();
                    return;
                }
                match CardAction::from_key(event.keystroke.key.as_str()) {
                    Some(CardAction::Step(delta)) => this.move_card_cursor(delta, cx),
                    Some(CardAction::Close) => this.close_move_card(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_down_out(
            cx.listener(|this, _: &gpui_kit::MouseDownEvent, window, cx| {
                this.close_move_card(window, cx);
            }),
        )
        .child(control(
            ElementId::Name("thread-move-heading".into()),
            Facts::label(heading.clone(), heading),
            h_flex()
                .w_full()
                .min_w_0()
                .ui_container()
                .type_title(cx)
                .child(div().flex_shrink_0().child("Move “"))
                .child(
                    div()
                        .id("thread-move-title")
                        .min_w_0()
                        .text_ellipsis()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                        .child(heading_title(&card.title)),
                )
                .child(div().flex_shrink_0().child("” to…")),
        ))
        .child(crate::design::search_field(
            "thread-move-search",
            "Search projects",
            &card.picker.card.input,
            window,
            cx,
        ))
        .child(current)
        .child(rows)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(format!("Folder and branch stay in {here}.")),
                )
                .child(crate::design::Keycap::new("thread-move-esc", "esc")),
        );
        div()
            .absolute()
            .bottom_0()
            .right_0()
            .w_0()
            .h_0()
            .child(deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(Edges::all(px(crate::theme::space(
                        crate::theme::SpaceStep::Sm,
                        cx,
                    ))))
                    .child(card),
            ))
            .into_any_element()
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
                .gap(px(space(SpaceStep::Xs, cx)))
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
                // Header ink follows focus, so this stays on the kit button.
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
            .gap_sm(cx)
            .px(px(space(SpaceStep::Lg, cx)))
            .h(px(fixed::BAR_HEIGHT))
            .type_body(cx)
            // The bar sits on the page's ground in both modes, so it reads in the terminal's ink rather than the window's.
            .text_color(terminal_color(Color::Foreground, cx))
            .ui_observe_as(Facts::label("Ended", line.clone()))
            // The exit sentence reads whole beside the steps; the tooltip keeps the whole line for the one that is not.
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
                row.child(
                    crate::design::Button::primary("start-again", "Start again")
                        .on_click(dispatch(StartAgain)),
                )
            })
            .when(reusable, |row| {
                let thread = id.clone();
                row.child(
                    crate::design::Button::secondary("new-thread-here", "New thread here…")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.new_thread_here(&thread, window, cx);
                        })),
                )
            })
            // Saving the diagnostics is the rare step, so it waits behind the bar's own menu and
            // appears only after a failure, where it can help.
            .when(recovery, |row| {
                row.child(control(
                    "ended-more",
                    Facts::button("More actions"),
                    IconButton::new(
                        "ended-more-button",
                        gpui_kit::assets::IconName::Ellipsis,
                        "More actions",
                    )
                    .menu(|menu, _, _| {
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
            .gap_sm(cx)
            .children(super::header::buttons(window, cx))
            .when(live, |header| {
                let tip = super::controls::tip(stop, &StopThread, cx);
                let focus = super::tab_stop(window, cx, "stop-focus");
                let ink = (!off).then(|| super::header::ink(&focus, window, cx));
                // Header ink follows focus, so this stays on the kit button.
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
            .when(self.title.move_card.is_some(), |header| {
                header.child(self.move_card_element(window, cx))
            })
            .when(archived, |header| {
                let focus = super::tab_stop(window, cx, "restore-focus");
                header.child(
                    crate::design::Button::quiet("restore", "Restore")
                        .focus(&focus)
                        .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx))),
                )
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
                .gap_sm(cx)
                .child(
                    crate::design::Button::primary("new-personal-thread", "New Personal thread")
                        .height(crate::design::Height::Form)
                        .content(
                            h_flex()
                                .items_center()
                                .gap_sm(cx)
                                .child(crate::design::control_label("New Personal thread", cx))
                                .child(welcome_keycap(
                                    "welcome-new-keycap",
                                    &NewThread,
                                    cx.theme().primary_foreground,
                                    cx,
                                )),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_personal_thread(window, cx);
                        })),
                )
                .child(
                    crate::design::Button::quiet("welcome-add-project", "Add project…")
                        .height(crate::design::Height::Form)
                        .content(
                            h_flex()
                                .items_center()
                                .gap_sm(cx)
                                .child(crate::design::control_label("Add project…", cx))
                                .child(welcome_keycap(
                                    "welcome-add-keycap",
                                    &AddProject,
                                    cx.theme().muted_foreground,
                                    cx,
                                )),
                        )
                        .on_click(dispatch(AddProject)),
                )
        });
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .pb(px(review::WELCOME_BOTTOM_LIFT))
            .gap(px(space(SpaceStep::Md, cx)))
            .child(
                div()
                    .id("welcome-mark")
                    .ui_container()
                    .mb(px(space(SpaceStep::Sm, cx)))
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

// The heading keeps whole words up to its budget and ends in an ellipsis. The full title stays in
// the tooltip, and in the heading's name for `kg ui`.
fn heading_title(title: &str) -> String {
    if title.chars().count() <= crate::design::fixed::MOVE_HEADING_CHARS {
        return title.to_owned();
    }
    let mut shown = String::new();
    for word in title.split_whitespace() {
        let next = if shown.is_empty() {
            word.to_owned()
        } else {
            format!("{shown} {word}")
        };
        if next.chars().count() > crate::design::fixed::MOVE_HEADING_CHARS {
            break;
        }
        shown = next;
    }
    if shown.is_empty() {
        shown = title
            .trim_start()
            .chars()
            .take(crate::design::fixed::MOVE_HEADING_CHARS)
            .collect();
    }
    format!("{shown}…")
}

fn empty_projects(query: &str) -> String {
    if query.is_empty() {
        "No other project matches.".to_owned()
    } else {
        format!("No project matches “{query}”. Clear the search to see them all.")
    }
}

fn index_of_add(picker: &crate::kagan::project_picker::ProjectPicker) -> usize {
    picker.card.search.matches.len()
}

fn add_footer(index: usize, selected: bool, cx: &mut Context<Kagan>) -> AnyElement {
    let row = crate::design::Row::new("thread-move-add-row", {
        h_flex()
            .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
            .child(
                Icon::new(IconName::Plus)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().type_body(cx).child("Add project").ui_container())
            .into_any_element()
    })
    .selected(selected)
    .build(cx)
    .on_click(cx.listener(move |this, _, window, cx| {
        this.move_card_click(index, window, cx);
    }));
    control(
        ElementId::Name("thread-move-add".into()),
        Facts {
            role: Role::MenuItem,
            selected: Some(selected),
            ..Facts::button("Add project")
        },
        row,
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::heading_title;

    #[test]
    fn a_short_heading_title_is_shown_whole() {
        assert_eq!(heading_title("Fix login"), "Fix login");
    }

    #[test]
    fn a_long_heading_title_is_cut_on_a_word() {
        assert_eq!(
            heading_title("Investigate the flaky checkout test"),
            "Investigate the flaky…"
        );
    }
}
