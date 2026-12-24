use gpui::{Context, EventEmitter, Task};
use kg_core::{CoreEvent, CoreEventItem, CoreEventSubscription, WorkspaceEvent};

pub(super) enum Bridge {
    InProcess { _task: Task<()> },
    Remote { _task: Task<()> },
}

pub(super) struct HostEvents {
    pub(super) _bridge: Bridge,
}

impl EventEmitter<WorkspaceEvent> for HostEvents {}

pub(super) fn spawn_events(
    subscription: CoreEventSubscription,
    cx: &mut Context<HostEvents>,
) -> Task<()> {
    let mut subscription = subscription;
    cx.spawn(async move |this, cx| {
        loop {
            let event = match subscription.recv().await {
                CoreEventItem::Event(event) => workspace_event(&event),
                CoreEventItem::Lagged(_) => WorkspaceEvent::Changed,
                CoreEventItem::Closed => break,
            };
            if this.update(cx, |_, cx| cx.emit(event)).is_err() {
                break;
            }
        }
    })
}

pub(super) fn workspace_event(event: &CoreEvent) -> WorkspaceEvent {
    match event {
        CoreEvent::WorkspaceChanged { .. } => WorkspaceEvent::Changed,
        CoreEvent::ThreadEvent { project_id, event } => WorkspaceEvent::Event {
            event: event.clone(),
            project_id: project_id.clone(),
        },
        CoreEvent::ScreenDirty { thread_id, extra } => {
            WorkspaceEvent::Screen(thread_id.clone(), *extra)
        }
        CoreEvent::Workspace(event) => event.clone(),
    }
}
