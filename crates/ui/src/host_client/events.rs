use gpui::{Context, EventEmitter, Task};
use kg_core::{
    CoreEvent, CoreEventItem, CoreEventSubscription, EventSubscription, WorkspaceEvent,
    WorkspaceHandle,
};

pub(super) struct HostEvents {
    queue: Option<async_channel::Receiver<WorkspaceEvent>>,
    _task: Task<()>,
    _subscription: Option<EventSubscription>,
}

impl EventEmitter<WorkspaceEvent> for HostEvents {}

impl HostEvents {
    pub(super) fn lossless(workspace: &WorkspaceHandle, cx: &mut Context<Self>) -> Self {
        let (events_tx, events_rx) = async_channel::unbounded();
        let (wake_tx, wake_rx) = async_channel::bounded(1);
        let subscription = workspace.subscribe(move |event| {
            if events_tx.try_send(event.clone()).is_ok() {
                let _ = wake_tx.try_send(());
            }
        });
        let task = cx.spawn(async move |this, cx| {
            while wake_rx.recv().await.is_ok() {
                if this.update(cx, |host, cx| host.drain(cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            queue: Some(events_rx),
            _task: task,
            _subscription: Some(subscription),
        }
    }

    pub(super) fn remote(subscription: CoreEventSubscription, cx: &mut Context<Self>) -> Self {
        Self {
            queue: None,
            _task: spawn_events(subscription, cx),
            _subscription: None,
        }
    }

    pub(super) fn drain(&mut self, cx: &mut Context<Self>) {
        let Some(queue) = &self.queue else {
            return;
        };
        let mut events = Vec::new();
        let mut last_screen: Option<(kg_domain::ThreadId, Option<u32>)> = None;
        while let Ok(event) = queue.try_recv() {
            match &event {
                WorkspaceEvent::Screen(thread, extra) => {
                    let key = (thread.clone(), *extra);
                    if last_screen.as_ref() == Some(&key) {
                        continue;
                    }
                    last_screen = Some(key);
                }
                _ => last_screen = None,
            }
            events.push(event);
        }
        for event in events {
            cx.emit(event);
        }
    }
}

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
