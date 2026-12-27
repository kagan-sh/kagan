use std::fmt;
use std::sync::Arc;

use kg_domain::prefs::PreferenceChanged;
use kg_domain::{Environment, Event, Project, ProjectId, SavedProgram, Section, Thread, ThreadId};
use tokio::sync::broadcast;

const EVENT_CAPACITY: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceEvent {
    Open,
    Skills,
    Settings,
    ProjectSettings(kg_domain::ProjectId),
    SettingsPlugins,
    #[doc = "Show the automations page, with a new automation for this project when one is named"]
    Automations(Option<kg_domain::ProjectId>),
    NewPlugin,
    NewSkill,
    Window(kg_domain::WindowOp),
    Event {
        event: Box<Event>,
        project_id: ProjectId,
    },
    Changed,
    #[doc = "A terminal's screen changed: the program's, or an extra one by number."]
    Screen(ThreadId, Option<u32>),
    Waiting(ThreadId),
    Finished(ThreadId),
    #[doc = "A thread may need the person; the window decides whether to post a system notification"]
    Notice(ThreadId, kg_domain::NotifyReason),
    #[doc = "A thread's waiting messages changed: the window redraws the rows over its box"]
    Queue(ThreadId),
    #[doc = "`kg notify test`: post one test system notification"]
    NotifyTest,
    #[doc = "An automation paused itself: its name, and why"]
    AutomationPaused(String, String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub generation: u64,
    pub projects: Vec<Project>,
    pub environments: Vec<Environment>,
    pub threads: Vec<Thread>,
    pub sections: Vec<Section>,
    pub saved_programs: Vec<SavedProgram>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoreEvent {
    WorkspaceChanged {
        generation: u64,
    },
    ThreadEvent {
        project_id: ProjectId,
        event: Box<Event>,
    },
    ScreenDirty {
        thread_id: ThreadId,
        extra: Option<u32>,
    },
    Workspace(WorkspaceEvent),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreferenceItem {
    Changed(Arc<PreferenceChanged>),
    Lagged(u64),
    Closed,
}

#[derive(Clone, Debug)]
struct BroadcastBus<T> {
    sender: broadcast::Sender<Arc<T>>,
}

impl<T> BroadcastBus<T> {
    fn new(capacity: usize) -> Self {
        Self {
            sender: broadcast::channel(capacity.max(1)).0,
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<Arc<T>> {
        self.sender.subscribe()
    }

    fn has_subscribers(&self) -> bool {
        self.sender.receiver_count() > 0
    }

    fn publish(&self, event: T) -> bool {
        if !self.has_subscribers() {
            return false;
        }
        self.sender.send(Arc::new(event)).is_ok()
    }
}

enum BroadcastItem<T> {
    Event(Arc<T>),
    Lagged(u64),
    Closed,
}

async fn recv<T>(receiver: &mut broadcast::Receiver<Arc<T>>) -> BroadcastItem<T> {
    match receiver.recv().await {
        Ok(event) => BroadcastItem::Event(event),
        Err(broadcast::error::RecvError::Lagged(skipped)) => BroadcastItem::Lagged(skipped),
        Err(broadcast::error::RecvError::Closed) => BroadcastItem::Closed,
    }
}

#[derive(Clone, Debug)]
pub struct PreferenceBus {
    bus: BroadcastBus<PreferenceChanged>,
}

pub struct PreferenceSubscription {
    receiver: broadcast::Receiver<Arc<PreferenceChanged>>,
}

impl fmt::Debug for PreferenceSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreferenceSubscription")
    }
}

impl Default for PreferenceBus {
    fn default() -> Self {
        Self::new(EVENT_CAPACITY)
    }
}

impl PreferenceBus {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            bus: BroadcastBus::new(capacity),
        }
    }

    #[must_use]
    pub fn subscribe(&self) -> PreferenceSubscription {
        PreferenceSubscription {
            receiver: self.bus.subscribe(),
        }
    }

    #[must_use]
    pub fn has_subscribers(&self) -> bool {
        self.bus.has_subscribers()
    }

    #[must_use]
    pub fn publish(&self, event: PreferenceChanged) -> bool {
        self.bus.publish(event)
    }
}

impl PreferenceSubscription {
    pub async fn recv(&mut self) -> PreferenceItem {
        match recv(&mut self.receiver).await {
            BroadcastItem::Event(event) => PreferenceItem::Changed(event),
            BroadcastItem::Lagged(skipped) => PreferenceItem::Lagged(skipped),
            BroadcastItem::Closed => PreferenceItem::Closed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoreEventItem {
    Event(Arc<CoreEvent>),
    Lagged(u64),
    Closed,
}

#[derive(Clone, Debug)]
pub struct CoreEventBus {
    bus: BroadcastBus<CoreEvent>,
}

pub struct CoreEventSubscription {
    receiver: broadcast::Receiver<Arc<CoreEvent>>,
}

impl fmt::Debug for CoreEventSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CoreEventSubscription")
    }
}

impl Default for CoreEventBus {
    fn default() -> Self {
        Self::new(EVENT_CAPACITY)
    }
}

impl CoreEventBus {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            bus: BroadcastBus::new(capacity),
        }
    }

    #[must_use]
    pub fn subscribe(&self) -> CoreEventSubscription {
        CoreEventSubscription {
            receiver: self.bus.subscribe(),
        }
    }

    #[must_use]
    pub fn has_subscribers(&self) -> bool {
        self.bus.has_subscribers()
    }

    #[must_use]
    pub fn publish(&self, event: CoreEvent) -> bool {
        self.bus.publish(event)
    }
}

impl CoreEventSubscription {
    pub async fn recv(&mut self) -> CoreEventItem {
        match recv(&mut self.receiver).await {
            BroadcastItem::Event(event) => CoreEventItem::Event(event),
            BroadcastItem::Lagged(skipped) => CoreEventItem::Lagged(skipped),
            BroadcastItem::Closed => CoreEventItem::Closed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::runtime::{Builder, Runtime};

    use super::{CoreEvent, CoreEventBus, CoreEventItem};

    fn runtime() -> Runtime {
        Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
            .expect("tokio runtime builds")
    }

    #[test]
    fn zero_subscriber_publish_is_a_fast_path_with_no_backlog() {
        let runtime = runtime();
        let bus = CoreEventBus::new(2);
        assert!(!bus.has_subscribers());
        assert!(!bus.publish(CoreEvent::WorkspaceChanged { generation: 1 }));
        let mut subscription = bus.subscribe();
        assert!(bus.has_subscribers());
        assert!(bus.publish(CoreEvent::WorkspaceChanged { generation: 2 }));
        runtime.block_on(async {
            let CoreEventItem::Event(event) = subscription.recv().await else {
                panic!("expected an event");
            };
            assert_eq!(*event, CoreEvent::WorkspaceChanged { generation: 2 });
        });
    }

    #[test]
    fn subscribers_receive_one_shared_arc() {
        let runtime = runtime();
        let bus = CoreEventBus::new(4);
        let mut first = bus.subscribe();
        let mut second = bus.subscribe();
        assert!(bus.publish(CoreEvent::WorkspaceChanged { generation: 7 }));
        runtime.block_on(async {
            let CoreEventItem::Event(first) = first.recv().await else {
                panic!("expected an event");
            };
            let CoreEventItem::Event(second) = second.recv().await else {
                panic!("expected an event");
            };
            assert!(Arc::ptr_eq(&first, &second));
        });
    }

    #[test]
    fn a_slow_subscriber_sees_lag_then_the_newest_events() {
        let runtime = runtime();
        let bus = CoreEventBus::new(2);
        let mut slow = bus.subscribe();
        for generation in 1..=5 {
            assert!(bus.publish(CoreEvent::WorkspaceChanged { generation }));
        }
        runtime.block_on(async {
            let CoreEventItem::Lagged(skipped) = slow.recv().await else {
                panic!("expected lag");
            };
            assert_eq!(skipped, 3);
            let mut seen = Vec::new();
            for _ in 0..2 {
                let CoreEventItem::Event(event) = slow.recv().await else {
                    panic!("expected an event");
                };
                let CoreEvent::WorkspaceChanged { generation } = *event else {
                    panic!("expected a workspace change");
                };
                seen.push(generation);
            }
            assert_eq!(seen, vec![4, 5]);
        });
    }

    #[test]
    fn a_subscriber_reports_closed_when_the_bus_is_dropped() {
        let runtime = runtime();
        let bus = CoreEventBus::new(2);
        let mut subscription = bus.subscribe();
        drop(bus);
        runtime.block_on(async {
            assert!(matches!(subscription.recv().await, CoreEventItem::Closed));
        });
    }
}
