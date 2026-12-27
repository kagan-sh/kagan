use std::sync::Arc;

use async_channel::Receiver;
use futures::{
    executor::block_on,
    future::{Either, select},
    pin_mut,
};
use kg_core::{
    CoreEvent, CoreEventItem, CoreEventSubscription, PreferenceItem, PreferenceSubscription,
    WorkspaceSnapshot,
};
use kg_domain::{PendingInteraction, PreferenceScope};
use kg_protocol::Topic;

use super::Host;
use super::session::{CoalesceKey, Session};
use super::wire::{PushEvent, PushFrame, WireEvent, WireFrame};

pub(super) fn spawn_events(
    session: Arc<Session>,
    host: Arc<dyn Host>,
    mut events: CoreEventSubscription,
    preferences: Option<PreferenceSubscription>,
    stop: Receiver<()>,
) {
    if let Some(preferences) = preferences {
        let preference_session = Arc::clone(&session);
        let preference_stop = stop.clone();
        std::thread::spawn(move || {
            preference_events(&preference_session, preferences, &preference_stop);
        });
    }
    std::thread::spawn(move || {
        let mut last_pending: Option<Vec<PendingInteraction>> = None;
        loop {
            let event = events.recv();
            let stopped = stop.recv();
            pin_mut!(event, stopped);
            let next = block_on(select(event, stopped));
            let item = match next {
                Either::Left((item, _)) => item,
                Either::Right(_) => return,
            };
            if session.is_closed() {
                return;
            }
            match item {
                CoreEventItem::Event(event) => {
                    on_event(&session, &*host, &event, &mut last_pending);
                }
                CoreEventItem::Lagged(_) => {
                    if session.subscribed(&Topic::Workspace)
                        || session.subscribed(&Topic::Interactions)
                    {
                        send_snapshot(&session, &*host);
                    }
                }
                CoreEventItem::Closed => return,
            }
        }
    });
}

fn on_event(
    session: &Session,
    host: &dyn Host,
    event: &CoreEvent,
    last_pending: &mut Option<Vec<PendingInteraction>>,
) {
    match event {
        CoreEvent::WorkspaceChanged { .. } => {
            let workspace = session.subscribed(&Topic::Workspace);
            let interactions = session.subscribed(&Topic::Interactions);
            if !workspace && !interactions {
                return;
            }
            let Ok(snapshot) = host.snapshot_for(workspace, interactions) else {
                return;
            };
            if interactions
                && let Some(pending) = &snapshot.pending
                && last_pending.as_ref() != Some(pending)
            {
                let _ = session.send_coalesced(
                    CoalesceKey::Pending,
                    &WireFrame::Event(WireEvent::PendingChanged { pending }),
                );
                *last_pending = Some(pending.clone());
            }
            if workspace && let Some(workspace) = &snapshot.workspace {
                send_workspace_changed(session, workspace);
            }
        }
        CoreEvent::ThreadEvent { event, .. } => {
            let topic = Topic::ThreadEvents {
                thread_id: event.thread_id.clone(),
            };
            if session.subscribed(&topic) {
                let _ = session.send(&WireFrame::Event(WireEvent::ThreadEvent {
                    thread_id: &event.thread_id,
                    event: event.as_ref(),
                }));
            }
        }
        CoreEvent::ScreenDirty { thread_id, extra } => {
            session.screen_dirty(thread_id, *extra);
        }
        CoreEvent::Workspace(event) => {
            if session.subscribed(&Topic::Notifications)
                && let Ok(Some(notification)) = host.notification(event)
            {
                let _ = session.send(&PushFrame::Event(PushEvent::Notification {
                    thread_id: &notification.thread_id,
                    kind: &notification.kind,
                    title: &notification.title,
                    body: &notification.body,
                    at: notification.at,
                }));
            }
        }
    }
}

fn preference_events(
    session: &Session,
    mut preferences: PreferenceSubscription,
    stop: &Receiver<()>,
) {
    loop {
        let event = preferences.recv();
        let stopped = stop.recv();
        pin_mut!(event, stopped);
        let item = match block_on(select(event, stopped)) {
            Either::Left((item, _)) => item,
            Either::Right(_) => return,
        };
        if session.is_closed() {
            return;
        }
        match item {
            PreferenceItem::Changed(changed) => {
                if changed.scope() == PreferenceScope::Shared
                    && session.subscribed(&Topic::Preferences)
                {
                    let _ = session.send(&PushFrame::Event(PushEvent::PreferenceChanged {
                        key: &changed.key,
                        value: &changed.value,
                    }));
                }
            }
            PreferenceItem::Lagged(_) => {}
            PreferenceItem::Closed => return,
        }
    }
}

fn send_workspace_changed(session: &Session, workspace: &WorkspaceSnapshot) {
    let _ = session.send_coalesced(
        CoalesceKey::Workspace,
        &WireFrame::Event(WireEvent::WorkspaceChanged {
            generation: workspace.generation,
            projects: &workspace.projects,
            threads: &workspace.threads,
            environments: &workspace.environments,
        }),
    );
}

pub(super) fn send_snapshot(session: &Session, host: &dyn Host) {
    let Ok(snapshot) = host.snapshot() else {
        return;
    };
    let _ = session.send(&WireFrame::Snapshot {
        generation: snapshot.workspace.generation,
        projects: &snapshot.workspace.projects,
        threads: &snapshot.workspace.threads,
        environments: &snapshot.workspace.environments,
        pending: &snapshot.pending,
    });
}
