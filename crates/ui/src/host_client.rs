use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::kagan::PersonAction;
use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task, Window};
use kg_core::{Grid, UiDispatch, WorkspaceEvent, WorkspaceHandle, WorkspaceSnapshot};
use kg_domain::{Keymap, Op, OpError, OpResult, PendingInteractionId, ProjectId, ThreadId};
use kg_protocol::GridSnapshot;
use serde_json::Value;

mod events;
mod views;

use events::HostEvents;

#[derive(Clone, Debug)]
pub struct HostClient {
    workspace: WorkspaceHandle,
    events: Entity<HostEvents>,
}

impl Global for HostClient {}

impl HostClient {
    #[cfg(test)]
    pub(crate) fn arm_event_pump(cx: &mut gpui::TestAppContext) {
        let app_cell = cx.app.clone();
        let app = cx.update(|cx| cx.to_async());
        let weak = cx.update(|cx| Self::global(cx).events.clone()).downgrade();
        kg_core::set_event_pump(std::rc::Rc::new(move || {
            if app_cell.try_borrow_mut().is_err() {
                return;
            }
            for _ in 0..2 {
                app.update(|cx| {
                    let _ = weak.update(cx, HostEvents::drain);
                });
            }
        }));
    }

    pub fn install_in_process(cx: &mut App, workspace: WorkspaceHandle) {
        let events = cx.new(|cx| HostEvents::lossless(&workspace, cx));
        let quit = workspace.clone();
        cx.on_app_quit(move |_| {
            quit.end_programs();
            async {}
        })
        .detach();
        cx.set_global(Self { workspace, events });
    }

    #[must_use]
    pub fn global(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    #[must_use]
    pub fn try_global(cx: &App) -> Option<Self> {
        cx.try_global::<Self>().cloned()
    }

    #[must_use]
    pub fn workspace(&self) -> &WorkspaceHandle {
        &self.workspace
    }

    #[must_use]
    pub fn updater(&self) -> Option<kg_core::Updater> {
        self.workspace.updater().ok()
    }

    #[must_use]
    pub(crate) fn snapshot(&self, _cx: &App) -> Arc<WorkspaceSnapshot> {
        match self.workspace.read(|workspace, _| workspace.snapshot()) {
            Ok(snapshot) => snapshot,
            Err(error) => panic!("workspace closed: {error}"),
        }
    }

    fn drain(&self, cx: &mut App) {
        self.events.update(cx, HostEvents::drain);
    }

    fn relay<T: 'static>(
        &self,
        task: impl std::future::Future<Output = T> + 'static,
        cx: &mut App,
    ) -> Task<T> {
        let events = self.events.downgrade();
        cx.spawn(async move |cx| {
            let result = task.await;
            let _ = cx.update(|cx| events.update(cx, HostEvents::drain));
            result
        })
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        if kg_core::asks_person(&op) {
            if crate::synthetic::is_synthetic() {
                crate::synthetic::mark_person_blocked();
            }
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        self.relay(self.workspace.dispatch(op), cx)
    }

    pub(crate) fn dispatch_person_only(
        &self,
        op: Op,
        _action: &PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        self.relay(self.workspace.dispatch(op), cx)
    }

    pub fn wake_shown(&self, id: &ThreadId, cx: &mut App) -> Task<Result<(), OpError>> {
        self.relay(self.workspace.wake_shown(id), cx)
    }

    pub(crate) fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        _action: &PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        self.relay(
            self.workspace
                .answer_fields(thread_id, interaction_id, option_id, fields),
            cx,
        )
    }

    pub(crate) fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        _action: &PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        self.relay(
            self.workspace.answer_standalone(interaction_id, option_id),
            cx,
        )
    }

    pub(crate) fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        _action: &PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        self.relay(
            self.workspace.cancel_question(thread_id, interaction_id),
            cx,
        )
    }

    #[must_use]
    pub fn grid(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        _cx: &App,
    ) -> Option<Arc<Grid>> {
        self.workspace
            .read(|workspace, _| workspace.grid(thread_id, terminal))
            .ok()
            .flatten()
    }

    pub fn grid_snapshot(
        &self,
        thread_id: &ThreadId,
        _cx: &mut App,
    ) -> Task<Result<Option<GridSnapshot>, OpError>> {
        Task::ready(Ok(self
            .workspace
            .read(|workspace, _| workspace.grid(thread_id, None))
            .ok()
            .flatten()
            .map(|grid| GridSnapshot::from(grid.as_ref()))))
    }

    pub fn subscribe_workspace<T, F>(&self, cx: &mut Context<T>, mut on_event: F) -> Subscription
    where
        T: 'static,
        F: FnMut(&mut T, &WorkspaceEvent, &mut Context<T>) + 'static,
    {
        cx.subscribe(&self.events, move |this, _, event, cx| {
            on_event(this, event, cx);
        })
    }

    pub fn subscribe_workspace_app<F>(&self, cx: &mut App, mut on_event: F) -> Subscription
    where
        F: FnMut(&WorkspaceEvent, &mut App) + 'static,
    {
        cx.subscribe(&self.events, move |_, event, cx| on_event(event, cx))
    }

    pub fn subscribe_workspace_in<T, F>(
        &self,
        window: &mut Window,
        cx: &mut Context<T>,
        mut on_event: F,
    ) -> Subscription
    where
        T: 'static,
        F: FnMut(&mut T, &WorkspaceEvent, &mut Window, &mut Context<T>) + 'static,
    {
        cx.subscribe_in(&self.events, window, move |this, _, event, window, cx| {
            on_event(this, event, window, cx);
        })
    }

    #[must_use]
    pub fn freeing_space(&self, _cx: &App) -> Option<bool> {
        self.workspace
            .read(|workspace, _| workspace.freeing_space())
            .ok()
    }

    #[must_use]
    pub fn data_dir(&self, _cx: &App) -> Option<PathBuf> {
        self.workspace
            .read(|workspace, _| workspace.data_dir().to_path_buf())
            .ok()
    }

    #[must_use]
    pub(crate) fn themes_dir(&self, cx: &App) -> PathBuf {
        match self.data_dir(cx) {
            Some(data) => data.join("themes"),
            None => panic!("the workspace is open"),
        }
    }

    #[must_use]
    pub fn keymap(&self, _cx: &App) -> Keymap {
        self.workspace
            .read(|workspace, _| workspace.keymap().clone())
            .unwrap_or_default()
    }

    pub(crate) fn reload_keymap(&self, cx: &mut App) -> Result<(), OpError> {
        let result = self
            .workspace
            .update(kg_core::Workspace::reload_keymap)
            .map_err(|_| OpError::Failed("workspace is not open".into()));
        if result.is_ok() {
            self.drain(cx);
        }
        result
    }

    pub(crate) fn set_ui_driver(&self, dispatch: UiDispatch, _cx: &mut App) -> Result<(), OpError> {
        self.workspace
            .update(|workspace, _| workspace.set_ui_driver(dispatch))
            .map_err(|_| OpError::Failed("workspace is not open".into()))
    }

    pub fn stop_for_quit(&self, cx: &mut App) -> Task<Result<(), OpError>> {
        self.relay(self.workspace.stop_for_quit(), cx)
    }

    pub fn quit_abandoned(&self) {
        let _ = self
            .workspace
            .update(|workspace, _| workspace.quit_abandoned());
    }

    #[must_use]
    pub fn keymap_error(&self, _cx: &App) -> Option<String> {
        self.workspace
            .read(|workspace, _| workspace.keymap_error().map(str::to_owned))
            .ok()
            .flatten()
    }

    pub(crate) fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: &str,
        run: bool,
        _action: &PersonAction,
        cx: &mut App,
    ) -> Task<Result<(), OpError>> {
        self.relay(self.workspace.approve_setup(project_id, hash, run), cx)
    }

    #[must_use]
    pub fn recovery(&self, id: &ThreadId, _cx: &App) -> bool {
        self.workspace
            .read(|workspace, _| workspace.recovery(id))
            .unwrap_or(false)
    }

    #[must_use]
    pub fn resting(&self, id: &ThreadId, _cx: &App) -> bool {
        self.workspace
            .read(|workspace, _| workspace.is_resting(id))
            .unwrap_or(false)
    }

    #[must_use]
    pub fn end_line(&self, id: &ThreadId, _cx: &App) -> Option<String> {
        self.workspace
            .read(|workspace, _| workspace.end_line(id))
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn stopped_line(&self, id: &ThreadId, _cx: &App) -> Option<String> {
        self.workspace
            .read(|workspace, _| workspace.stopped_line(id))
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn saved_icon_for_line(&self, line: &str, _cx: &App) -> Option<Arc<[u8]>> {
        self.workspace
            .read(|workspace, _| workspace.saved_icon_for_line(line))
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn saved_icon(&self, path: &Path, _cx: &App) -> Option<Arc<[u8]>> {
        self.workspace
            .read(|workspace, _| workspace.saved_icon(path))
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn is_saved_acp(&self, line: &str, _cx: &App) -> bool {
        let line = line.trim();
        self.workspace
            .read(|workspace, _| workspace.is_saved_acp(line))
            .unwrap_or(false)
    }

    #[must_use]
    pub fn is_preview(&self, _cx: &App) -> Option<bool> {
        self.workspace
            .read(|workspace, _| workspace.is_preview())
            .ok()
    }

    #[must_use]
    pub fn screen_note(&self, id: &ThreadId, _cx: &App) -> Option<&'static str> {
        self.workspace
            .read(|workspace, _| workspace.screen_note(id))
            .ok()
            .flatten()
    }
}

#[cfg(test)]
mod tests;
