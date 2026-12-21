use std::fmt;
use std::sync::Arc;

use kg_domain::{Environment, Event, Project, ProjectId, SavedProgram, Section, Thread, ThreadId};
use tokio::sync::broadcast;

use crate::workspace::{Workspace, WorkspaceEvent};

const EVENT_CAPACITY: usize = 256;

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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoreEventItem {
    Event(Arc<CoreEvent>),
    Lagged(u64),
    Closed,
}

#[derive(Clone, Debug)]
pub struct CoreEventBus {
    sender: broadcast::Sender<Arc<CoreEvent>>,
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
            sender: broadcast::channel(capacity.max(1)).0,
        }
    }

    #[must_use]
    pub fn subscribe(&self) -> CoreEventSubscription {
        CoreEventSubscription {
            receiver: self.sender.subscribe(),
        }
    }

    #[must_use]
    pub fn has_subscribers(&self) -> bool {
        self.sender.receiver_count() > 0
    }

    #[must_use]
    pub fn publish(&self, event: CoreEvent) -> bool {
        if !self.has_subscribers() {
            return false;
        }
        self.sender.send(Arc::new(event)).is_ok()
    }
}

impl CoreEventSubscription {
    pub async fn recv(&mut self) -> CoreEventItem {
        match self.receiver.recv().await {
            Ok(event) => CoreEventItem::Event(event),
            Err(broadcast::error::RecvError::Lagged(skipped)) => CoreEventItem::Lagged(skipped),
            Err(broadcast::error::RecvError::Closed) => CoreEventItem::Closed,
        }
    }
}

impl Workspace {
    #[must_use]
    pub fn subscribe_events(&self) -> CoreEventSubscription {
        self.bus.subscribe()
    }

    pub(crate) fn mirror(&self, event: &WorkspaceEvent) {
        if !self.bus.has_subscribers() {
            return;
        }
        match event {
            WorkspaceEvent::Changed => {
                let generation = self.snapshot_generation;
                let _ = self.bus.publish(CoreEvent::WorkspaceChanged { generation });
            }
            WorkspaceEvent::Event { event, project_id } => {
                let _ = self.bus.publish(CoreEvent::ThreadEvent {
                    project_id: project_id.clone(),
                    event: event.clone(),
                });
            }
            WorkspaceEvent::Screen(thread_id, extra) => {
                let _ = self.bus.publish(CoreEvent::ScreenDirty {
                    thread_id: thread_id.clone(),
                    extra: *extra,
                });
            }
            _ => {}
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
