use std::sync::Arc;

use async_channel::Receiver;
use kg_core::{CoreEvent, CoreEventItem, CoreEventSubscription, WorkspaceSnapshot};
use kg_domain::{PendingInteraction, PreferenceScope, ThreadId};
use kg_protocol::{
    HostEvent, HostFrame, NotificationEvent, PreferenceDelta, Topic, WorkspaceState,
};

use super::host::Host;
use super::session::{CoalesceKey, Session};
use super::transport::spawn_blocking;

#[derive(Default)]
struct EventState {
    pending: Option<Vec<PendingInteraction>>,
}

pub(super) fn spawn_events(
    session: Arc<Session>,
    host: Arc<dyn Host>,
    mut events: CoreEventSubscription,
    stop: Receiver<()>,
) {
    super::transport::spawn_task(async move {
        let mut state = EventState::default();
        loop {
            let item = tokio::select! {
                biased;
                _ = stop.recv() => return,
                item = events.recv() => item,
            };
            if session.is_closed() {
                return;
            }
            match item {
                CoreEventItem::Event(event) => {
                    on_event(&session, &host, &event, &mut state).await;
                }
                CoreEventItem::Lagged(skipped) => {
                    if session.has_topics() {
                        let _ = session.send(&HostFrame::Event(HostEvent::Lagged { skipped }));
                    }
                    if session.subscribed(&Topic::Workspace)
                        || session.subscribed(&Topic::Interactions)
                    {
                        send_snapshot(&session, &host).await;
                    }
                }
                CoreEventItem::Closed => return,
            }
        }
    });
}

async fn on_event(
    session: &Session,
    host: &Arc<dyn Host>,
    event: &CoreEvent,
    state: &mut EventState,
) {
    match event {
        CoreEvent::WorkspaceChanged { .. } => {
            workspace_changed(session, host, state).await;
        }
        CoreEvent::ThreadEvent { event, .. } => {
            let topic = Topic::ThreadEvents {
                thread_id: event.thread_id.clone(),
            };
            if session.subscribed(&topic) {
                let mut cursors = session.lock_thread_cursors().await;
                session.send_thread_event(&mut cursors, event);
            }
        }
        CoreEvent::ScreenDirty { thread_id, extra } => {
            screen_dirty(session, host, thread_id, *extra).await;
        }
        CoreEvent::PreferenceChanged(changed) => {
            if changed.scope() == PreferenceScope::Shared && session.subscribed(&Topic::Preferences)
            {
                let _ = session.send(&HostFrame::Event(HostEvent::PreferenceChanged(
                    PreferenceDelta {
                        key: changed.key.clone(),
                        value: changed.value.clone(),
                    },
                )));
            }
        }
        CoreEvent::Workspace(event) => {
            if session.subscribed(&Topic::Notifications) {
                let host = Arc::clone(host);
                let event = event.clone();
                let notification = spawn_blocking(move || host.notification(&event)).await;
                if let Ok(Some(notification)) = notification {
                    let _ = session.send(&HostFrame::Event(HostEvent::Notification(
                        NotificationEvent {
                            thread_id: notification.thread_id,
                            kind: notification.kind,
                            title: notification.title,
                            body: notification.body,
                            at: notification.at,
                        },
                    )));
                }
            }
        }
    }
}

async fn workspace_changed(session: &Session, host: &Arc<dyn Host>, state: &mut EventState) {
    let workspace = session.subscribed(&Topic::Workspace);
    let interactions = session.subscribed(&Topic::Interactions);
    if !workspace && !interactions {
        return;
    }
    let host = Arc::clone(host);
    let Ok(snapshot) = spawn_blocking(move || host.snapshot_for(workspace, interactions)).await
    else {
        return;
    };
    if interactions
        && let Some(pending) = &snapshot.pending
        && state.pending.as_ref() != Some(pending)
    {
        let _ = session.send_coalesced(
            CoalesceKey::Pending,
            &HostFrame::Event(HostEvent::PendingChanged {
                pending: pending.clone(),
            }),
        );
        state.pending = Some(pending.clone());
    }
    if workspace && let Some(workspace) = &snapshot.workspace {
        session.set_workspace(workspace_state(workspace));
    }
}

async fn screen_dirty(
    session: &Session,
    host: &Arc<dyn Host>,
    thread_id: &ThreadId,
    extra: Option<u32>,
) {
    if !session.capabilities().compact_grid {
        session.screen_dirty(thread_id, extra);
        return;
    }
    let topic = Topic::TerminalScreen {
        thread_id: thread_id.clone(),
    };
    if !session.subscribed(&topic) {
        return;
    }
    let host = Arc::clone(host);
    let requested = thread_id.clone();
    let Some(mut grid) = spawn_blocking(move || host.compact_grid(&requested, extra)).await else {
        return;
    };
    grid.terminal = extra;
    session.set_grid(thread_id.clone(), extra, grid);
}

fn workspace_state(workspace: &WorkspaceSnapshot) -> WorkspaceState {
    WorkspaceState {
        generation: workspace.generation,
        projects: workspace.projects.clone(),
        environments: workspace.environments.clone(),
        threads: workspace.threads.clone(),
        sections: workspace.sections.clone(),
        saved_programs: workspace.saved_programs.clone(),
    }
}

pub(super) async fn send_snapshot(session: &Session, host: &Arc<dyn Host>) {
    let host = Arc::clone(host);
    let Ok(snapshot) = spawn_blocking(move || host.snapshot()).await else {
        return;
    };
    let workspace = snapshot.workspace.clone();
    let pending = snapshot.pending();
    let frame = HostFrame::Snapshot {
        generation: workspace.generation,
        projects: workspace.projects.clone(),
        threads: workspace.threads.clone(),
        environments: workspace.environments.clone(),
        sections: snapshot.sections,
        saved_programs: snapshot.saved_programs,
        thread_runtimes: snapshot.thread_runtimes,
        queued: snapshot.queued,
        pending_interactions: snapshot.pending_interactions,
        standalone_approvals: snapshot.standalone_approvals,
        pending,
    };
    let _ = session.send_snapshot(&frame, workspace_state(&workspace));
}
