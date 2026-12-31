use super::actions::{self, SaveDiagnostics, StartAgain};
use super::archive_prompt::confirm_archive;
use super::{Kagan, OpenChat};
use crate::kagan::chat::view::ChatView;
use crate::kagan::controls::picked_path;
use crate::kagan::dispatch;
use crate::kagan::screen::state::Shown;
use crate::kagan::shown::state::ThreadPick;
use crate::kagan::thread_key::ThreadKey;
use crate::kagan::toast::state::Toast;
use std::collections::BTreeSet;

use crate::HostClient;
use crate::terminal::TerminalView;
use crate::terminal::events::TerminalEvent;
use gpui::{App, AppContext as _, Context, Focusable as _, PathPromptOptions, Window};
use kg_domain::{
    Op, OpError, OpResult, PreferenceOp, ProjectId, Thread, ThreadId, ThreadOp, archive_span,
};

const MAX_CACHED_CHATS: usize = 8;

impl Kagan {
    #[cfg(test)]
    pub(crate) fn cached_chats_for_test(&self) -> usize {
        self.chats.len()
    }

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

    pub(crate) fn shown_key(&self, cx: &App) -> Option<ThreadKey> {
        let thread = self.shown_thread(cx)?;
        ThreadKey::of(thread, cx)
    }

    pub(crate) fn shown_project(&self, cx: &App) -> Option<ProjectId> {
        if self.in_settings() {
            return None;
        }
        match (self.shown_thread(cx), self.screen.shown()) {
            (Some(id), _) => self.record(&id, cx).map(|thread| thread.project_id),
            (None, Shown::Start(project)) => Some(project.clone()),
            (None, Shown::Nothing | Shown::Thread(_) | Shown::Chat(_)) => None,
        }
    }
    pub(super) fn record(&self, id: &ThreadId, cx: &App) -> Option<Thread> {
        if let Some(thread) = self
            .sidebar
            .read(cx)
            .listing
            .threads
            .iter()
            .find(|thread| thread.id == *id)
            .or(self.open_thread.as_ref().filter(|thread| thread.id == *id))
        {
            return Some(thread.clone());
        }
        // An archived thread is in no list, so its record comes from the host.
        HostClient::global(cx).thread(id, cx)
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
        if let Some(thread) = HostClient::global(cx)
            .thread(&id, cx)
            .filter(|thread| thread.visibility == kg_domain::Visibility::Visible)
        {
            self.open_thread = Some(thread);
        } else if self
            .open_thread
            .as_ref()
            .is_none_or(|thread| thread.id != id)
        {
            self.open_thread = None;
        }
    }

    pub(super) fn waited(&mut self, id: &ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen.current(), crate::kagan::screen::state::Center::Work(Shown::Thread(view)) if view.read(cx).thread() == id)
            || matches!(self.screen.current(), crate::kagan::screen::state::Center::Work(Shown::Chat(view)) if view.read(cx).thread() == id)
        {
            dispatch::logged(Op::Thread(ThreadOp::MarkRead { id: id.clone() }), cx);
        } else {
            self.refresh(window, cx);
        }
    }

    pub(super) fn read_shown(&self, cx: &mut Context<Self>) {
        let shown = match self.screen.current() {
            crate::kagan::screen::state::Center::Work(Shown::Thread(view)) => {
                Some(view.read(cx).thread().clone())
            }
            crate::kagan::screen::state::Center::Work(Shown::Chat(view)) => {
                Some(view.read(cx).thread().clone())
            }
            _ => None,
        };
        if let Some(id) = shown
            && HostClient::global(cx)
                .thread(&id, cx)
                .is_some_and(|thread| thread.mark == kg_domain::ThreadMark::Done)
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
        // A chat of a thread that is gone is not shown again, so it is let go here.
        let mut stale = Vec::new();
        for chat in &self.chats {
            if self.record(&chat.id, cx).is_none() {
                stale.push(chat.id.clone());
            }
        }
        self.chats.retain(|chat| !stale.contains(&chat.id));
        let chat = self
            .record(&id, cx)
            .is_some_and(|thread| thread.link == kg_domain::Link::Acp);
        if chat {
            let view = if let Some(pos) = self.chats.iter().position(|chat| chat.id == id) {
                let chat = self.chats.remove(pos);
                chat.view.update(cx, |view, cx| view.reshown(window, cx));
                let view = chat.view.clone();
                self.chats.push(chat);
                view
            } else {
                let view = cx.new(|cx| {
                    ChatView::new(id.clone(), crate::kagan::chat::Place::Center, window, cx)
                });
                self.chats.push(OpenChat {
                    id: id.clone(),
                    view: view.clone(),
                    _requests: cx.subscribe_in(
                        &view,
                        window,
                        crate::kagan::chat::center::heard_chat,
                    ),
                });
                while self.chats.len() > MAX_CACHED_CHATS {
                    self.chats.remove(0);
                }
                view
            };
            self.show_work(Shown::Chat(view), window, cx);
            self.typed_watch = None;
        } else {
            let view =
                cx.new(|cx| TerminalView::new(id.clone(), None, self.terminal_font_size, cx));
            self.show_work(Shown::Thread(view.clone()), window, cx);
            self.typed_watch = Some(cx.subscribe_in(&view, window, Self::heard_terminal));
        }
        self.focus_work(window, cx);
        self.sidebar.update(cx, |sidebar, _| sidebar.choose(None));
        self.shown_changed(window, cx);
        self.note_shown(cx);
        dispatch::wake_shown(&id, cx);
        dispatch::logged(Op::Thread(ThreadOp::MarkRead { id }), cx);
        cx.notify();
    }

    pub(super) fn heard_terminal(
        &mut self,
        _: &gpui::Entity<TerminalView>,
        event: &TerminalEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalEvent::Typed => self.typed(cx),
            TerminalEvent::Copied(text) => self.copy(text.clone(), None, cx),
            TerminalEvent::OpenLink(link) => self.open_link(link, true, window, cx),
        }
    }

    pub(super) fn shown_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_preview_folder(cx);
        self.load_changes(cx);
        self.load_details(cx);
        self.sync_tabs(window, cx);
        self.tell_host(window, cx);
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
        let task = crate::kagan::dispatch::send(op, cx);
        self.follow(task, cx, then);
    }

    pub(super) fn run_then_person_only(
        &self,
        op: Op,
        action: crate::kagan::PersonAction,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<OpResult, OpError>, &mut Window, &mut Context<Self>)
        + 'static,
    ) {
        let task = crate::kagan::dispatch::send_person_only(op, action, cx);
        self.follow(task, cx, then);
    }

    fn follow(
        &self,
        task: gpui::Task<Result<OpResult, OpError>>,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<OpResult, OpError>, &mut Window, &mut Context<Self>)
        + 'static,
    ) {
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = cx.update_window(window, |_, window, cx| {
                _ = this.update(cx, |this, cx| {
                    this.screen.take_page_question();
                    then(this, result, window, cx);
                });
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn expect_page_question_for_test(&mut self) {
        self.screen.expect_page_question();
    }

    #[cfg(test)]
    pub(crate) fn page_question_pending_for_test(&self) -> bool {
        self.screen.page_asks_for_test()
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
            Ok(OpResult::Thread(thread)) => {
                self.open_thread = Some(thread.clone());
                self.select(thread.id, window, cx);
            }
            Ok(_) => self.refresh(window, cx),
            Err(error) => {
                self.note = Some(format!("Could not {action}: {error}").into());
                cx.notify();
            }
        }
    }

    pub(super) fn new_thread(
        &mut self,
        _: &actions::NewThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_new_thread(None, window, cx).is_err() {
            self.say("Add a project first.", cx);
        }
    }

    pub(super) fn stop(&mut self, _: &actions::StopThread, _: &mut Window, cx: &mut Context<Self>) {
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
        _: &actions::TogglePinned,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.shown_thread(cx) {
            Some(id) => self.set_pinned(&id, cx),
            None => self.say("Open a thread first.", cx),
        }
    }

    fn set_pinned(&self, id: &ThreadId, cx: &mut Context<Self>) {
        let Some(thread) = self.record(id, cx) else {
            return;
        };
        let pin = ThreadOp::SetPinned {
            id: thread.id,
            pinned: !thread.pinned,
        };
        self.run(Op::Thread(pin), "change the pin", cx);
    }

    pub(super) fn move_thread(&self, id: &ThreadId, project: ProjectId, cx: &mut Context<Self>) {
        let (from, to, was) = {
            let projects = &self.sidebar.read(cx).listing.projects;
            let suffixes = super::sidebar::parent_suffixes(projects);
            let record = self.record(id, cx);
            (
                record.as_ref().map(|thread| {
                    super::sidebar::project_name(projects, &suffixes, &thread.project_id)
                }),
                super::sidebar::project_name(projects, &suffixes, &project),
                record.and_then(|thread| thread.environment_id),
            )
        };
        let op = ThreadOp::Move {
            id: id.clone(),
            project_id: project,
        };
        // Filing a thread is not opening it: a row's menu leaves the shown thread as it is.
        self.run_then(
            Op::Thread(op),
            cx,
            move |this, result, window, cx| match result {
                Ok(OpResult::Thread(moved)) => {
                    this.note = None;
                    this.refresh(window, cx);
                    // The move re-files the thread; the toast says the one fact the screen cannot: a
                    // thread out of Personal runs in its new project's folder.
                    if moved.environment_id != was {
                        this.show_toast(Toast::said(format!("Moved to {to}.")), cx);
                    } else if let Some(from) = from {
                        this.show_toast(
                            Toast::said(format!("Folder and branch stay in {from}.")),
                            cx,
                        );
                    }
                }
                Ok(_) => {
                    this.note = None;
                    this.refresh(window, cx);
                }
                Err(error) => this.finish(Err(error), "move the thread", window, cx),
            },
        );
    }

    pub(super) fn thread_pick(
        &mut self,
        id: &ThreadId,
        pick: ThreadPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            ThreadPick::Stop => self.stop(&actions::StopThread, window, cx),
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
                self.begin_rename(&actions::RenameThread, window, cx);
            }
            ThreadPick::CopyId => self.copy_thread_id(id, cx),
            ThreadPick::OpenMove => {
                if let Some(thread) = self.record(id, cx) {
                    self.open_move_menu_for(&thread, window, cx);
                }
            }
            ThreadPick::OpenParent(parent) => {
                self.dismiss_thread_menus(cx);
                self.select(parent, window, cx);
            }
            ThreadPick::AttachParent => {
                if let Some(thread) = self.record(id, cx) {
                    self.open_parent_picker_for(&thread, window, cx);
                }
            }
            ThreadPick::DetachParent => {
                self.dismiss_thread_menus(cx);
                self.set_thread_parent(id, None, cx);
            }
            ThreadPick::NewAutomation => {
                crate::kagan::automations::new_automation_from_thread(self, id, window, cx);
            }
            ThreadPick::SaveDiagnostics => self.save_diagnostics(&SaveDiagnostics, window, cx),
        }
    }

    fn copy_thread_id(&mut self, id: &ThreadId, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.to_string()));
        self.show_toast(Toast::said("Copied".to_owned()), cx);
    }

    pub(super) fn copy_shown_thread_id(
        &mut self,
        _: &actions::CopyThreadId,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.shown_thread(cx) {
            Some(id) => self.copy_thread_id(&id, cx),
            None => self.say("Open a thread first.", cx),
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
        _: &actions::RestoreThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore(window, cx);
    }

    pub(super) fn archive(
        &mut self,
        _: &actions::ArchiveThread,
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
        let Some(thread) = self.record(id, cx) else {
            return;
        };
        // The dialog takes the keyboard, so the row it was opened from is remembered now.
        let from_row = self.sidebar.read(cx).holds_row(id, window, cx);
        let records = HostClient::global(cx).thread_records(cx);
        let children = archive_span(&records, &thread.id);
        if children == 0 {
            self.archive_now(&thread, from_row, cx);
            return;
        }
        let confirm = crate::kagan::dispatch::send(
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
                    confirm_archive(this, &thread, children, from_row, window, cx);
                } else {
                    _ = this.update(cx, |this, cx| {
                        this.archive_now(&thread, from_row, cx);
                    });
                }
            });
        })
        .detach();
    }

    pub(super) fn archive_now(&mut self, thread: &Thread, from_row: bool, cx: &mut Context<Self>) {
        let id = thread.id.clone();
        let records = HostClient::global(cx).thread_records(cx);
        let leaving = archived_with(&records, &id);
        let shown_leaves = self
            .shown_thread(cx)
            .is_some_and(|shown| leaving.contains(&shown));
        let next = (shown_leaves || from_row)
            .then(|| self.next_thread(&id, &leaving, cx))
            .flatten();
        self.dismiss_thread_menus(cx);
        if shown_leaves {
            self.close_rename();
        }
        self.show_toast(
            Toast {
                message: format!("Archived “{}”", thread.title).into(),
                action: None,
                undo: leaving,
            },
            cx,
        );
        if !shown_leaves && !from_row {
            self.run(
                Op::Thread(ThreadOp::Archive { id }),
                "archive the thread",
                cx,
            );
            return;
        }
        self.run_then(
            Op::Thread(ThreadOp::Archive { id }),
            cx,
            move |this, result, window, cx| {
                let archived = result.is_ok();
                this.finish(result, "archive the thread", window, cx);
                if !archived {
                    return;
                }
                if shown_leaves {
                    if let Some(next) = next {
                        this.select(next, window, cx);
                    } else {
                        this.cancel_build_start();
                        this.show_work(Shown::Nothing, window, cx);
                        window.focus(&this.focus, cx);
                    }
                } else if let Some(next) = next {
                    let row = crate::kagan::sidebar::state::thread_row(&next);
                    this.sidebar
                        .update(cx, |sidebar, cx| sidebar.reveal_row(&row, window, cx));
                } else {
                    let focus = this.sidebar.read(cx).focus().clone();
                    window.focus(&focus, cx);
                }
            },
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
        if HostClient::global(cx).is_remote() {
            let alias = HostClient::global(cx)
                .remote_alias()
                .unwrap_or_else(|| "this host".to_owned());
            super::remote::open_project_dialog(cx.weak_entity(), &alias, window, cx);
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add project".into()),
        });
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Some(path) = picked_path(picked).await {
                _ = cx.update_window(window, |_, window, cx| {
                    _ = this.update(cx, |_, cx| Self::add_picked_project(path, window, cx));
                });
            }
        })
        .detach();
    }
}
// Unarchive fails while the owner is still archived, so the owner is listed first.
pub(super) fn archived_with(threads: &[Thread], id: &ThreadId) -> Vec<ThreadId> {
    let mut ids = vec![id.clone()];
    for owned in kg_domain::leaving_thread_ids(threads, id)
        .into_iter()
        .skip(1)
    {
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
