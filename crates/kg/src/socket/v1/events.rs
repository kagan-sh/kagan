use std::{collections::HashMap, sync::Arc};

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
use kg_domain::{PendingInteraction, PreferenceScope, ThreadId};
use kg_protocol::{
    CompactGrid, HostEvent, HostFrame, NotificationEvent, PreferenceDelta, Topic, WorkspaceDelta,
    WorkspaceState,
};

use super::host::Host;
use super::session::{CoalesceKey, Session};

#[derive(Default)]
struct EventState {
    pending: Option<Vec<PendingInteraction>>,
    workspace: Option<WorkspaceState>,
    grids: HashMap<(ThreadId, Option<u32>), CompactGrid>,
}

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
        let mut state = EventState::default();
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
                    on_event(&session, &*host, &event, &mut state);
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

fn on_event(session: &Session, host: &dyn Host, event: &CoreEvent, state: &mut EventState) {
    match event {
        CoreEvent::WorkspaceChanged { .. } => {
            workspace_changed(session, host, state);
        }
        CoreEvent::ThreadEvent { event, .. } => {
            let topic = Topic::ThreadEvents {
                thread_id: event.thread_id.clone(),
            };
            if session.subscribed(&topic) {
                let _ = session.send(&HostFrame::Event(HostEvent::ThreadEvent {
                    thread_id: event.thread_id.clone(),
                    event: Box::new(event.as_ref().clone()),
                }));
            }
        }
        CoreEvent::ScreenDirty { thread_id, extra } => {
            screen_dirty(session, host, thread_id, *extra, state);
        }
        CoreEvent::Workspace(event) => {
            if session.subscribed(&Topic::Notifications)
                && let Ok(Some(notification)) = host.notification(event)
            {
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

fn workspace_changed(session: &Session, host: &dyn Host, state: &mut EventState) {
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
        let current = workspace_state(workspace);
        if session.capabilities().workspace_deltas {
            let delta = workspace_delta(state.workspace.as_ref(), &current);
            state.workspace = Some(current);
            let _ = session.send_coalesced(
                CoalesceKey::Workspace,
                &HostFrame::Event(HostEvent::WorkspaceDelta(delta)),
            );
        } else {
            state.workspace = Some(current);
            let _ = session.send_coalesced(
                CoalesceKey::Workspace,
                &HostFrame::Event(HostEvent::WorkspaceChanged {
                    generation: workspace.generation,
                    projects: workspace.projects.clone(),
                    threads: workspace.threads.clone(),
                    environments: workspace.environments.clone(),
                }),
            );
        }
    }
}

fn screen_dirty(
    session: &Session,
    host: &dyn Host,
    thread_id: &ThreadId,
    extra: Option<u32>,
    state: &mut EventState,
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
    let Some(snapshot) = host.grid_terminal(thread_id, extra) else {
        return;
    };
    let mut current = CompactGrid::from_snapshot(&snapshot);
    current.terminal = extra;
    let key = (thread_id.clone(), extra);
    let previous = state.grids.get(&key).cloned().unwrap_or_default();
    let update = CompactGrid::diff(&previous, &current);
    state.grids.insert(key, current);
    let _ = session.send_coalesced(
        CoalesceKey::Screen(thread_id.clone(), extra),
        &HostFrame::Event(HostEvent::GridUpdate(update)),
    );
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

fn workspace_delta(previous: Option<&WorkspaceState>, current: &WorkspaceState) -> WorkspaceDelta {
    let default_state = WorkspaceState::default();
    let previous = previous.unwrap_or(&default_state);
    WorkspaceDelta {
        generation: current.generation,
        upserted_projects: current.projects.clone(),
        removed_projects: removed(&previous.projects, &current.projects, |item| {
            item.id.clone()
        }),
        upserted_environments: current.environments.clone(),
        removed_environments: removed(&previous.environments, &current.environments, |item| {
            item.id.clone()
        }),
        upserted_threads: current.threads.clone(),
        removed_threads: removed(&previous.threads, &current.threads, |item| item.id.clone()),
        upserted_sections: current.sections.clone(),
        removed_sections: removed(&previous.sections, &current.sections, |item| {
            item.id.clone()
        }),
        upserted_saved_programs: current.saved_programs.clone(),
        removed_saved_programs: removed(
            &previous.saved_programs,
            &current.saved_programs,
            |item| item.name.clone(),
        ),
    }
}

fn removed<T, K: Clone + PartialEq>(
    previous: &[T],
    current: &[T],
    key: impl Fn(&T) -> K,
) -> Vec<K> {
    previous
        .iter()
        .map(&key)
        .filter(|item| !current.iter().any(|next| key(next) == *item))
        .collect()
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
                    let _ = session.send(&HostFrame::Event(HostEvent::PreferenceChanged(
                        PreferenceDelta {
                            key: changed.key.clone(),
                            value: changed.value.clone(),
                        },
                    )));
                }
            }
            PreferenceItem::Lagged(_) => {}
            PreferenceItem::Closed => return,
        }
    }
}

pub(super) fn send_snapshot(session: &Session, host: &dyn Host) {
    let Ok(snapshot) = host.snapshot() else {
        return;
    };
    let _ = session.send(&HostFrame::Snapshot {
        generation: snapshot.workspace.generation,
        projects: snapshot.workspace.projects.clone(),
        threads: snapshot.workspace.threads.clone(),
        environments: snapshot.workspace.environments.clone(),
        pending: snapshot.pending,
    });
}
