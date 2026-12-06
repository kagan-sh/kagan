use super::screen;
use super::shown::ThreadPick;
use super::{
    ArchiveThread, Kagan, NewThread, RenameThread, RestoreThread, SaveDiagnostics, Shown,
    StartAgain, StopThread, TogglePinned, toast::Toast,
};
use crate::kagan::dispatch;
use std::collections::BTreeSet;

use crate::terminal::{TerminalView, Typed};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::v_flex;
use gpui_kit::{
    App, AppContext as _, Context, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, PathPromptOptions, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{
    Op, OpError, OpResult, PreferenceOp, ProjectId, Thread, ThreadId, ThreadOp, archive_span,
};

impl Kagan {
    pub(super) fn listed<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Thread> {
        self.sidebar
            .read(cx)
            .listing
            .threads
            .iter()
            .filter(|thread| thread.archived_at.is_none())
    }

    pub(crate) fn shown_thread(&self, cx: &App) -> Option<ThreadId> {
        match self.screen.shown() {
            Shown::Thread(view) if !self.in_settings() => Some(view.read(cx).thread().clone()),
            Shown::Chat(view) if !self.in_settings() => Some(view.read(cx).thread().clone()),
            Shown::Thread(_) | Shown::Chat(_) | Shown::Nothing | Shown::Start(_) => None,
        }
    }

    pub(crate) fn shown_project(&self, cx: &App) -> Option<ProjectId> {
        if self.in_settings() {
            return None;
        }
        match (self.shown_thread(cx), self.screen.shown()) {
            (Some(id), _) => self.record(&id, cx).map(|thread| thread.project_id.clone()),
            (None, Shown::Start(project)) => Some(project.clone()),
            (None, Shown::Nothing | Shown::Thread(_) | Shown::Chat(_)) => None,
        }
    }
    pub(super) fn record<'a>(&'a self, id: &ThreadId, cx: &'a App) -> Option<&'a Thread> {
        // An archived thread is in no list, so its record comes from the workspace.
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        self.sidebar
            .read(cx)
            .listing
            .threads
            .iter()
            .find(|thread| thread.id == *id)
            .or(self.open_thread.as_ref().filter(|thread| thread.id == *id))
            .or_else(|| workspace.thread(id).map(|t| t.read(cx).record()))
    }

    pub(super) fn note_shown(&mut self, cx: &App) {
        let Some(id) = self.screen.covered_thread(cx) else {
            self.open_thread = None;
            return;
        };
        if self
            .sidebar
            .read(cx)
            .listing
            .threads
            .iter()
            .any(|thread| thread.id == id)
        {
            self.open_thread = None;
            return;
        }
        self.open_thread = Workspace::global(cx)
            .read(cx)
            .thread(&id)
            .map(|thread| thread.read(cx).record().clone())
            .filter(|thread| thread.visibility == kg_domain::Visibility::Visible);
    }

    pub(super) fn waited(&mut self, id: &ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen.current(), screen::Center::Work(Shown::Thread(view)) if view.read(cx).thread() == id)
            || matches!(self.screen.current(), screen::Center::Work(Shown::Chat(view)) if view.read(cx).thread() == id)
        {
            dispatch::logged(Op::Thread(ThreadOp::MarkRead { id: id.clone() }), cx);
        } else {
            self.refresh(window, cx);
        }
    }

    pub(super) fn read_shown(&self, cx: &mut Context<Self>) {
        let shown = match self.screen.current() {
            screen::Center::Work(Shown::Thread(view)) => Some(view.read(cx).thread().clone()),
            screen::Center::Work(Shown::Chat(view)) => Some(view.read(cx).thread().clone()),
            _ => None,
        };
        if let Some(id) = shown
            && Workspace::global(cx)
                .read(cx)
                .thread(&id)
                .is_some_and(|thread| thread.read(cx).record().mark == kg_domain::ThreadMark::Done)
        {
            dispatch::logged(Op::Thread(ThreadOp::MarkRead { id }), cx);
        }
    }

    pub(crate) fn select(&mut self, id: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.reveal_thread(&id, cx));
        super::notify::clear(&id, cx);
        self.start_on_load = None;
        if self.start.build_thread.as_ref() != Some(&id) {
            self.cancel_build_start();
        }
        let chat = self
            .record(&id, cx)
            .is_some_and(|thread| thread.link == kg_domain::Link::Acp);
        if chat {
            let entity = cx.entity().downgrade();
            let view = cx.new(|cx| {
                crate::kagan::chat::ChatView::new(
                    id.clone(),
                    entity,
                    crate::kagan::chat::Place::Center,
                    window,
                    cx,
                )
            });
            self.show_work(Shown::Chat(view), window, cx);
            self.typed_watch = None;
        } else {
            let view =
                cx.new(|cx| TerminalView::new(id.clone(), None, self.terminal_font_size, cx));
            self.show_work(Shown::Thread(view.clone()), window, cx);
            self.typed_watch = Some(cx.subscribe(&view, |this, _, _: &Typed, cx| this.typed(cx)));
        }
        self.focus_work(window, cx);
        self.sidebar.update(cx, |sidebar, _| sidebar.choose(None));
        self.shown_changed(window, cx);
        self.note_shown(cx);
        dispatch::logged(Op::Thread(ThreadOp::MarkRead { id }), cx);
        cx.notify();
    }

    pub(super) fn shown_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_changes(cx);
        self.load_details(cx);
        self.sync_tabs(window, cx);
        self.tell_host(window, cx);
        self.sync_replaced(window, cx);
    }

    pub(super) fn show_start(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Picking a project while the plugin ask is open moves the ask there and keeps the words.
        if self.start.has_ask() {
            self.start.follow_project();
            self.show_work(Shown::Start(project.clone()), window, cx);
            self.sidebar
                .update(cx, |sidebar, _| sidebar.choose(Some(project.clone())));
            // The agents are the same everywhere; rereading keeps the project's own default
            // program in step with the project the ask now shows.
            self.picker.update(cx, |picker, cx| {
                picker.reload(Some(project.clone()), window, cx);
            });
            self.load_branches(project, cx);
            if let Some(focus) = self.start.ask_focus() {
                window.focus(focus, cx);
            }
            self.tell_host(window, cx);
            cx.notify();
            return;
        }
        self.open_start(&project, window, cx);
        self.load_branches(project, cx);
    }

    // Opens the new-thread screen for a project. It does not read the project's branches.
    pub(super) fn open_start(
        &mut self,
        project: &ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_build_start();
        self.start_on_load = None;
        let previous = self.screen.covered_thread(cx);
        self.screen.remember_center(window, cx);
        self.show_work(Shown::Start(project.clone()), window, cx);
        self.sidebar
            .update(cx, |sidebar, _| sidebar.choose(Some(project.clone())));
        self.start.reset();
        self.start.return_to = previous;
        self.remember_worktree_root(cx);
        self.picker.update(cx, |picker, cx| {
            picker.load(Some(project.clone()), window, cx);
        });
        if let Some(title) = self.start.title.clone() {
            title.update(cx, |title, cx| title.set_value("", window, cx));
            window.focus(&title.read(cx).focus_handle(cx), cx);
        } else {
            self.picker
                .update(cx, |picker, cx| picker.focus(window, cx));
        }
        self.tell_host(window, cx);
        cx.notify();
    }

    pub(super) fn run(&self, op: Op, action: &'static str, cx: &mut Context<Self>) {
        self.run_then(op, cx, move |this, result, window, cx| {
            this.finish(result, action, window, cx);
        });
    }

    pub(super) fn run_then(
        &self,
        op: Op,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<OpResult, OpError>, &mut Window, &mut Context<Self>)
        + 'static,
    ) {
        let task = Workspace::dispatch(op, cx);
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = cx.update_window(window, |_, window, cx| {
                _ = this.update(cx, |this, cx| then(this, result, window, cx));
            });
        })
        .detach();
    }

    pub(super) fn finish(
        &mut self,
        result: Result<OpResult, OpError>,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if result.is_ok() {
            self.note = None;
        }
        match result {
            Ok(OpResult::Thread(thread)) => self.select(thread.id, window, cx),
            Ok(_) => self.refresh(window, cx),
            Err(error) => {
                self.note = Some(format!("Could not {action}: {error}").into());
                cx.notify();
            }
        }
    }

    pub(super) fn new_thread(
        &mut self,
        _: &NewThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self
            .sidebar
            .read(cx)
            .chosen()
            .cloned()
            .or_else(|| {
                self.shown_thread(cx)
                    .and_then(|id| self.record(&id, cx).map(|thread| thread.project_id.clone()))
            })
            .or_else(|| {
                self.sidebar
                    .read(cx)
                    .listing
                    .projects
                    .first()
                    .map(|project| project.id.clone())
            });
        match project {
            Some(project) => self.show_start(project, window, cx),
            None => self.say("Add a project first.", cx),
        }
    }

    pub(super) fn stop(&mut self, _: &StopThread, _: &mut Window, cx: &mut Context<Self>) {
        match self.shown_thread(cx) {
            Some(id) => self.run(Op::Thread(ThreadOp::Stop { id }), "stop the thread", cx),
            None => self.say("Open a thread first.", cx),
        }
    }

    pub(super) fn save_diagnostics(
        &mut self,
        _: &SaveDiagnostics,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_then(
            kg_domain::Op::Diagnostics(kg_domain::DiagnosticsOp::Export { path: None }),
            cx,
            |this, result, _, cx| {
                match result {
                    Ok(kg_domain::OpResult::Diagnostics { path }) => {
                        this.note = None;
                        this.show_toast(
                            Toast {
                                message: format!("Saved diagnostics to {}", path.display()).into(),
                                action: None,
                                undo: Vec::new(),
                            },
                            cx,
                        );
                    }
                    Err(error) => {
                        this.note = Some(format!("Could not save diagnostics: {error}").into());
                    }
                    Ok(_) => {}
                }
                cx.notify();
            },
        );
    }

    pub(super) fn start_again(&mut self, _: &StartAgain, _: &mut Window, cx: &mut Context<Self>) {
        match self.shown_thread(cx) {
            Some(id) => self.run(
                Op::Thread(ThreadOp::StartAgain { id }),
                "start the thread again",
                cx,
            ),
            None => self.say("Open a thread first.", cx),
        }
    }

    pub(super) fn toggle_pinned(
        &mut self,
        _: &TogglePinned,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.shown_thread(cx) {
            Some(id) => self.set_pinned(&id, cx),
            None => self.say("Open a thread first.", cx),
        }
    }

    fn set_pinned(&self, id: &ThreadId, cx: &mut Context<Self>) {
        let Some(thread) = self.record(id, cx).cloned() else {
            return;
        };
        let pin = ThreadOp::SetPinned {
            id: thread.id,
            pinned: !thread.pinned,
        };
        self.run(Op::Thread(pin), "change the pin", cx);
    }

    pub(super) fn thread_pick(
        &mut self,
        id: &ThreadId,
        pick: ThreadPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            ThreadPick::Pin => self.set_pinned(id, cx),
            ThreadPick::Notify(level) => self.run(
                Op::Thread(ThreadOp::Notify {
                    id: id.clone(),
                    level,
                }),
                "set the notifications",
                cx,
            ),
            ThreadPick::Archive => self.archive_thread(id, window, cx),
            ThreadPick::Rename => {
                if self.shown_thread(cx).as_ref() != Some(id) {
                    self.select(id.clone(), window, cx);
                }
                self.begin_rename(&RenameThread, window, cx);
            }
            ThreadPick::NewAutomation => self.new_automation_from_thread(id, window, cx),
            ThreadPick::SaveDiagnostics => self.save_diagnostics(&SaveDiagnostics, window, cx),
        }
    }

    pub(crate) fn restore(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.shown_thread(cx) {
            Some(id) => self.run(
                Op::Thread(ThreadOp::Unarchive { id }),
                "restore the thread",
                cx,
            ),
            None => self.say("Open a thread first.", cx),
        }
    }

    pub(super) fn restore_thread(
        &mut self,
        _: &RestoreThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore(window, cx);
    }

    pub(super) fn archive(
        &mut self,
        _: &ArchiveThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.shown_thread(cx) {
            Some(id) => self.archive_thread(&id, window, cx),
            None => self.say("Open a thread first.", cx),
        }
    }

    pub(super) fn archive_thread(
        &mut self,
        id: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.record(id, cx).cloned() else {
            return;
        };
        let children = archive_span(&self.sidebar.read(cx).listing.threads, &thread.id);
        if children == 0 {
            self.archive_now(&thread, window, cx);
            return;
        }
        let confirm = Workspace::dispatch(
            Op::Preference(PreferenceOp::Get {
                key: kg_domain::prefs::CONFIRM_ARCHIVE.into(),
            }),
            cx,
        );
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            // An unset preference asks, so a person who never chose hears about the children.
            let ask = !matches!(
                confirm.await,
                Ok(OpResult::Setting(serde_json::Value::Bool(false)))
            );
            _ = cx.update_window(handle, |_, window, cx| {
                if ask {
                    confirm_archive(this, thread, children, window, cx);
                } else {
                    _ = this.update(cx, |this, cx| this.archive_now(&thread, window, cx));
                }
            });
        })
        .detach();
    }

    pub(super) fn archive_now(
        &mut self,
        thread: &Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = thread.id.clone();
        let leaving = archived_with(&Workspace::global(cx).read(cx).thread_records(cx), &id);
        let shown_leaves = self
            .shown_thread(cx)
            .is_some_and(|shown| leaving.contains(&shown));
        let next = shown_leaves
            .then(|| self.next_thread(&id, &leaving, cx))
            .flatten();
        self.dismiss_thread_menus(cx);
        if shown_leaves {
            self.close_rename();
            if let Some(next) = next {
                self.select(next, window, cx);
            } else {
                self.cancel_build_start();
                self.show_work(Shown::Nothing, window, cx);
                window.focus(&self.focus, cx);
            }
        }
        self.show_toast(
            Toast {
                message: format!("Archived “{}”", thread.title).into(),
                action: None,
                undo: leaving,
            },
            cx,
        );
        self.run(
            Op::Thread(ThreadOp::Archive { id }),
            "archive the thread",
            cx,
        );
    }

    pub(super) fn undo_archive(
        &mut self,
        ids: Vec<ThreadId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = ids.first() {
            self.select(id.clone(), window, cx);
        }
        for id in ids {
            self.run(
                Op::Thread(ThreadOp::Unarchive { id }),
                "restore the thread",
                cx,
            );
        }
    }

    pub(super) fn next_thread(
        &self,
        id: &ThreadId,
        leaving: &[ThreadId],
        cx: &App,
    ) -> Option<ThreadId> {
        let leaving: BTreeSet<&ThreadId> = leaving.iter().collect();
        let rows = self.sidebar.read(cx).thread_ids(&self.shows(cx), cx);
        let stays = |row: &ThreadId| !leaving.contains(row);
        let neighbor = rows.iter().position(|row| row == id).and_then(|index| {
            rows.iter()
                .skip(index + 1)
                .find(|row| stays(row))
                .or_else(|| rows.iter().take(index).rev().find(|row| stays(row)))
                .cloned()
        });
        neighbor.or_else(|| {
            self.listed(cx)
                .find(|thread| stays(&thread.id))
                .map(|thread| thread.id.clone())
        })
    }

    pub(super) fn pick_project(window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add project".into()),
        });
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            _ = cx.update_window(window, |_, window, cx| {
                _ = this.update(cx, |_, cx| Self::add_picked_project(path, window, cx));
            });
        })
        .detach();
    }
}
// Unarchive fails while the owner is still archived, so the owner is listed first.
pub(super) fn archived_with(threads: &[Thread], id: &ThreadId) -> Vec<ThreadId> {
    let mut ids = vec![id.clone()];
    for owned in kg_domain::owned_thread_ids(threads, id).into_iter().skip(1) {
        if threads
            .iter()
            .find(|thread| thread.id == owned)
            .is_some_and(|thread| thread.archived_at.is_none())
        {
            ids.push(owned);
        }
    }
    ids
}

fn confirm_archive(
    kagan: gpui_kit::WeakEntity<Kagan>,
    thread: Thread,
    children: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let prompt = cx.new(|cx| ArchivePrompt {
        children,
        dont_ask: false,
        focus: cx.focus_handle().tab_stop(true).tab_index(1),
    });
    let focus = cx.focus_handle().tab_stop(true);
    let shown = prompt.clone();
    let read = prompt.clone();
    let id = thread.id.clone();
    let title = thread.title.clone();
    let footer_focus = focus.clone();
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let kagan = kagan.clone();
        let id = id.clone();
        let read = read.clone();
        dialog
            .confirm()
            .title(format!("Archive “{title}”?"))
            .description(shown.clone())
            .footer(archive_footer(&footer_focus, cx))
            .on_ok(move |_, window, cx| {
                if read.read(cx).dont_ask {
                    dispatch::logged(
                        Op::Preference(PreferenceOp::Set {
                            key: kg_domain::prefs::CONFIRM_ARCHIVE.into(),
                            value: serde_json::Value::Bool(false),
                        }),
                        cx,
                    );
                }
                _ = kagan.update(cx, |kagan, cx| {
                    if let Some(thread) = kagan.record(&id, cx).cloned() {
                        kagan.archive_now(&thread, window, cx);
                    }
                });
                true
            })
    });
    // The checkbox has the keyboard: Space ticks it and Enter takes the archive.
    window.focus(&focus, cx);
}

fn archive_footer(focus: &FocusHandle, cx: &App) -> DialogFooter {
    let archive = div()
        .id("archive-confirm")
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Archive")
        })
        .track_focus(focus)
        .h_6()
        .min_w(px(80.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .bg(cx.theme().primary)
        .text_color(cx.theme().primary_foreground)
        .type_body(cx)
        .focus(|archive| archive.border_1().border_color(cx.theme().ring))
        .child("Archive")
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        });
    let cancel = div()
        .id("archive-cancel")
        .ui_observe_as(Facts::button("Cancel"))
        .child(
            Button::new("button-archive-cancel")
                .small()
                .outline()
                .label("Cancel")
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Cancel), cx);
                }),
        );
    DialogFooter::new().child(cancel).child(archive)
}

pub(crate) fn archive_line(children: usize) -> String {
    match children {
        1 => "Also archives 1 child thread.".to_owned(),
        children => format!("Also archives {children} child threads."),
    }
}

struct ArchivePrompt {
    children: usize,
    dont_ask: bool,
    focus: FocusHandle,
}

impl gpui_kit::Render for ArchivePrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = archive_line(self.children);
        v_flex()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id("archive-children")
                    .ui_container()
                    .aria_label(line.clone())
                    .child(line),
            )
            .child(
                div()
                    .id("archive-dont-ask")
                    .ui_observe_as(Facts {
                        focus: Some(self.focus.clone()),
                        role: Role::CheckBox,
                        selected: Some(self.dont_ask),
                        ..Facts::button("Don’t ask again")
                    })
                    .track_focus(&self.focus)
                    .tab_stop(true)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.dont_ask = !this.dont_ask;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dont_ask = !this.dont_ask;
                        cx.notify();
                    }))
                    .child(
                        Checkbox::new("archive-dont-ask-box")
                            .label("Don’t ask again")
                            .checked(self.dont_ask)
                            .tab_stop(false),
                    ),
            )
    }
}
