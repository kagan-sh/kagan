use std::{collections::BTreeMap, sync::Arc};

use async_channel::Receiver;
use kg_core::{CoreEvent, CoreEventItem, CoreEventSubscription, WorkspaceSnapshot};
use kg_domain::{PendingInteraction, PreferenceScope, QueuedMessage, ThreadId, ThreadRuntime};
use kg_protocol::{
    HostEvent, HostFrame, NotificationEvent, PreferenceDelta, Topic, WorkspaceState,
};

use super::host::{EventSnapshot, Host};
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
                    state.pending = None;
                    if session.subscribed(&Topic::Workspace) {
                        send_snapshot(&session, &host).await;
                    } else if session.subscribed(&Topic::Interactions) {
                        workspace_changed(&session, &host, &mut state).await;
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
            session.deliver_thread_event(event);
        }
        CoreEvent::ScreenDirty { thread_id, extra } => {
            screen_dirty(session, thread_id, *extra);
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
    let EventSnapshot {
        workspace: workspace_snapshot,
        thread_runtimes,
        queued,
        pending,
    } = snapshot;
    if interactions
        && let Some(pending) = pending
        && state.pending.as_ref() != Some(&pending)
    {
        let _ = session.send_coalesced(
            CoalesceKey::Pending,
            &HostFrame::Event(HostEvent::PendingChanged {
                pending: pending.clone(),
            }),
        );
        state.pending = Some(pending);
    }
    if workspace && let Some(workspace) = &workspace_snapshot {
        session.set_workspace(workspace_state(workspace, &thread_runtimes, &queued));
    }
}

fn screen_dirty(session: &Session, thread_id: &ThreadId, extra: Option<u32>) {
    session.screen_dirty(thread_id, extra);
}

fn workspace_state(
    workspace: &WorkspaceSnapshot,
    thread_runtimes: &BTreeMap<ThreadId, ThreadRuntime>,
    queued: &BTreeMap<ThreadId, Vec<QueuedMessage>>,
) -> WorkspaceState {
    WorkspaceState {
        generation: workspace.generation,
        projects: workspace.projects.clone(),
        environments: workspace.environments.clone(),
        threads: workspace.threads.clone(),
        sections: workspace.sections.clone(),
        saved_programs: workspace.saved_programs.clone(),
        thread_runtimes: thread_runtimes.clone(),
        queued: queued.clone(),
    }
}

pub(super) async fn send_snapshot(session: &Session, host: &Arc<dyn Host>) {
    if !session.subscribed(&Topic::Workspace) {
        return;
    }
    let host = Arc::clone(host);
    let Ok(snapshot) = spawn_blocking(move || host.snapshot()).await else {
        return;
    };
    let workspace = snapshot.workspace.clone();
    let pending = snapshot.pending();
    let state = workspace_state(&workspace, &snapshot.thread_runtimes, &snapshot.queued);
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
    let _ = session.send_snapshot(&frame, state);
}
