use gpui::{Context, EventEmitter, Task};
use kg_client::{ClientEvent, NoiseClient};
use kg_core::{EventSubscription, WorkspaceEvent, WorkspaceHandle};
use kg_domain::ProjectId;

pub(super) struct HostEvents {
    queue: Option<async_channel::Receiver<WorkspaceEvent>>,
    _task: Task<()>,
    _subscription: Option<EventSubscription>,
}

impl EventEmitter<WorkspaceEvent> for HostEvents {}

fn drain_task(wake_rx: async_channel::Receiver<()>, cx: &mut Context<HostEvents>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        while wake_rx.recv().await.is_ok() {
            if this.update(cx, HostEvents::drain).is_err() {
                break;
            }
        }
    })
}

impl HostEvents {
    pub(super) fn lossless(workspace: &WorkspaceHandle, cx: &mut Context<Self>) -> Self {
        let (events_tx, events_rx) = async_channel::unbounded();
        let (wake_tx, wake_rx) = async_channel::bounded(1);
        let subscription = workspace.subscribe(move |event| {
            if events_tx.try_send(event.clone()).is_ok() {
                let _ = wake_tx.try_send(());
            }
        });
        Self {
            queue: Some(events_rx),
            _task: drain_task(wake_rx, cx),
            _subscription: Some(subscription),
        }
    }

    pub(super) fn remote(client: &NoiseClient, cx: &mut Context<Self>) -> Self {
        let (events_tx, events_rx) = async_channel::unbounded();
        let (wake_tx, wake_rx) = async_channel::bounded(1);
        let client = client.clone();
        let runtime = kg_core::tokio_runtime();
        runtime
            .spawn(async move {
                let mut stream = client.events();
                while let Some(event) = stream.recv().await {
                    if let Some(mapped) = map_client_event(&client, event)
                        && events_tx.try_send(mapped).is_ok()
                    {
                        let _ = wake_tx.try_send(());
                    }
                }
            })
            .detach();
        Self {
            queue: Some(events_rx),
            _task: drain_task(wake_rx, cx),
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

fn map_client_event(client: &NoiseClient, event: ClientEvent) -> Option<WorkspaceEvent> {
    match event {
        ClientEvent::ThreadEvent { thread_id, event } => {
            let project_id = client.snapshot().thread(&thread_id).map_or_else(
                || ProjectId(String::new()),
                |thread| thread.project_id.clone(),
            );
            Some(WorkspaceEvent::Event { event, project_id })
        }
        ClientEvent::Terminal {
            thread_id,
            terminal,
            ..
        }
        | ClientEvent::ScreenDirty {
            thread_id,
            terminal,
            ..
        } => Some(WorkspaceEvent::Screen(thread_id, terminal)),
        ClientEvent::Workspace { .. }
        | ClientEvent::Snapshot { .. }
        | ClientEvent::Resynced { .. }
        | ClientEvent::Lagged { .. }
        | ClientEvent::StreamLagged { .. }
        | ClientEvent::Connected { .. }
        | ClientEvent::Disconnected { .. }
        | ClientEvent::Pending { .. }
        | ClientEvent::Preference { .. } => Some(WorkspaceEvent::Changed),
        ClientEvent::Notification(notification) => map_notification(
            notification.thread_id,
            &notification.kind,
            notification.title,
            notification.body,
        ),
        ClientEvent::Waiting { .. } => None,
    }
}

pub(super) fn map_notification(
    thread_id: kg_domain::ThreadId,
    kind: &str,
    title: String,
    body: String,
) -> Option<WorkspaceEvent> {
    use kg_domain::NotifyReason;
    match kind {
        "turn_ended" => Some(WorkspaceEvent::Notice(thread_id, NotifyReason::TurnEnded)),
        "asked" => Some(WorkspaceEvent::Notice(thread_id, NotifyReason::Asked)),
        "failed" => Some(WorkspaceEvent::Notice(thread_id, NotifyReason::Failed)),
        "queue" => Some(WorkspaceEvent::Queue(thread_id)),
        "automation_paused" => Some(WorkspaceEvent::AutomationPaused(title, body)),
        _ => None,
    }
}
