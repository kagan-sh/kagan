use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::module::{HostError, HostModule, HostValue};
use async_channel::{Receiver, Sender};
use kg_domain::{PluginId, ProjectId, ThreadId};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::area::{from_host, to_host};
use crate::page::MESSAGE_CAP;
use crate::runtime::error_kind::UNLOADED;

pub(crate) const TOOL_TIMEOUT: Duration = Duration::from_mins(2);

pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) const INSTRUCT_TIMEOUT: Duration = Duration::from_secs(2);

const OTHER_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Job<'a> {
    Call {
        name: &'a str,
        input: &'a Value,
        caller: &'a PluginId,
    },
    Schedule {
        name: &'a str,
    },
    Tool {
        name: &'a str,
        input: &'a Value,
        thread_id: &'a ThreadId,
    },
    Instruct {
        thread_id: &'a ThreadId,
        project_id: &'a ProjectId,
    },
    Event {
        #[serde(rename = "type")]
        type_name: &'a str,
        thread_id: &'a ThreadId,
        project_id: &'a ProjectId,
        data: &'a Value,
    },
    Command {
        command: &'a str,
        thread_id: &'a Option<ThreadId>,
        project_id: &'a Option<ProjectId>,
    },
    Cli {
        command: &'a str,
        argv: &'a [String],
        cwd: String,
        thread_id: &'a Option<ThreadId>,
        project_id: &'a Option<ProjectId>,
    },
    Page {
        panel_id: &'a str,
        message: &'a Value,
    },
}

impl Job<'_> {
    pub(crate) fn fields(&self) -> Map<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(fields)) => fields,
            _ => Map::new(),
        }
    }

    /// The timeouts in `docs/plugin-api.md`.
    pub(crate) fn timeout(&self) -> Duration {
        match self {
            Self::Tool { .. } | Self::Cli { .. } | Self::Schedule { .. } => TOOL_TIMEOUT,
            Self::Call { .. } => CALL_TIMEOUT,
            Self::Instruct { .. } => INSTRUCT_TIMEOUT,
            Self::Event { .. } | Self::Command { .. } | Self::Page { .. } => OTHER_TIMEOUT,
        }
    }

    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Call { name, .. } | Self::Tool { name, .. } | Self::Schedule { name } => name,
            Self::Cli { command, .. } | Self::Command { command, .. } => command,
            Self::Instruct { .. } => "instruct",
            Self::Event { type_name, .. } => type_name,
            Self::Page { panel_id, .. } => panel_id,
        }
    }
}

type Fields = Map<String, Value>;
pub(crate) type Reply = Result<Value, String>;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    kg_process::lock(mutex)
}

pub(crate) const PAGE_PENDING_CAP: usize = 32;
pub(crate) const PAGE_PENDING_BYTES: usize = MESSAGE_CAP;

pub(crate) enum Ended {
    Unloaded,
    TimedOut,
}

struct PageBounds {
    pages: AtomicUsize,
    bytes: AtomicUsize,
}

impl PageBounds {
    fn try_add(&self, bytes: usize) -> bool {
        let pages = self.pages.load(Ordering::Relaxed);
        let held = self.bytes.load(Ordering::Relaxed);
        if pages >= PAGE_PENDING_CAP || held.saturating_add(bytes) > PAGE_PENDING_BYTES {
            return false;
        }
        self.pages.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        true
    }

    fn release(&self, bytes: usize) {
        self.pages.fetch_sub(1, Ordering::Relaxed);
        self.bytes.fetch_sub(bytes, Ordering::Relaxed);
    }

    fn bytes(&self) -> usize {
        self.bytes.load(Ordering::Relaxed)
    }
}

struct PageTicket {
    job: Fields,
    alive: Weak<()>,
    bytes: usize,
    bounds: Arc<PageBounds>,
}

impl Drop for PageTicket {
    fn drop(&mut self) {
        self.bounds.release(self.bytes);
    }
}

enum Queued {
    Job(Fields),
    // The body waits in [`Jobs::page_waiting`]; the channel carries only the id.
    Page(String),
}

/// One plugin's job queue. Never shared: unloading a plugin closes its queue, so a shared
/// queue would hand the next plugin's job to a dead one.
pub(crate) struct Jobs {
    queue: (Sender<Queued>, Receiver<Queued>),
    open: RefCell<BTreeMap<String, Sender<Reply>>>,
    // Page jobs waiting for `next()`. A timeout drops their bodies from here.
    // Arc and Mutex, not Rc: the `Send` `next()` future takes a ticket from it.
    page_waiting: Arc<Mutex<BTreeMap<String, PageTicket>>>,
    bounds: Arc<PageBounds>,
    next: Cell<u64>,
}

impl Jobs {
    pub(crate) fn new() -> Rc<Self> {
        Rc::new(Self {
            queue: async_channel::unbounded(),
            open: RefCell::default(),
            page_waiting: Arc::new(Mutex::new(BTreeMap::new())),
            bounds: Arc::new(PageBounds {
                pages: AtomicUsize::new(0),
                bytes: AtomicUsize::new(0),
            }),
            next: Cell::new(1),
        })
    }

    pub(crate) fn pending_page_bytes(&self) -> usize {
        self.bounds.bytes()
    }

    /// Queues `job` and returns its id and where its reply arrives. The reply channel
    /// closes without a value when the plugin unloads.
    pub(crate) fn send(&self, job: &Job<'_>) -> Option<(String, Receiver<Reply>)> {
        let id = self.next_id();
        let mut job = job.fields();
        job.insert("id".into(), id.clone().into());
        let (reply, replied) = async_channel::bounded(1);
        self.open.borrow_mut().insert(id.clone(), reply);
        if self.queue.0.try_send(Queued::Job(job)).is_err() {
            self.forget(&id);
            return None;
        }
        Some((id, replied))
    }

    pub(crate) fn send_page(
        &self,
        job: &Job<'_>,
        alive: Weak<()>,
        bytes: usize,
    ) -> Option<(String, Receiver<Reply>)> {
        alive.upgrade()?;
        if !self.bounds.try_add(bytes) {
            return None;
        }
        let id = self.next_id();
        let mut job = job.fields();
        job.insert("id".into(), id.clone().into());
        let (reply, replied) = async_channel::bounded(1);
        self.open.borrow_mut().insert(id.clone(), reply);
        lock(&self.page_waiting).insert(
            id.clone(),
            PageTicket {
                job,
                alive,
                bytes,
                bounds: self.bounds.clone(),
            },
        );
        if self.queue.0.try_send(Queued::Page(id.clone())).is_err() {
            self.free_page(&id);
            self.forget(&id);
            return None;
        }
        Some((id, replied))
    }

    pub(crate) fn forget(&self, id: &str) {
        self.open.borrow_mut().remove(id);
    }

    pub(crate) async fn settled(
        &self,
        id: &str,
        replied: &Receiver<Reply>,
        timer: impl Future<Output = ()>,
    ) -> Result<Reply, Ended> {
        match futures::future::select(pin!(replied.recv()), pin!(timer)).await {
            futures::future::Either::Left((reply, _)) => {
                let _ = lock(&self.page_waiting).remove(id);
                self.forget(id);
                reply.map_err(|_| Ended::Unloaded)
            }
            futures::future::Either::Right(((), _)) => {
                self.free_page(id);
                self.forget(id);
                Err(Ended::TimedOut)
            }
        }
    }

    /// Rejects the plugin's pending `next()` and drops every open job.
    pub(crate) fn close(&self) {
        self.queue.0.close();
        self.open.borrow_mut().clear();
        lock(&self.page_waiting).clear();
    }

    fn settle(&self, id: &str, reply: Reply) -> Result<HostValue, HostError> {
        let _ = lock(&self.page_waiting).remove(id);
        let sender = self
            .open
            .borrow_mut()
            .remove(id)
            .ok_or_else(|| HostError::new(format!("no open job {id}")))?;
        // The waiter may have timed out and dropped its end.
        let _ = sender.try_send(reply);
        Ok(HostValue::Null)
    }

    fn next_id(&self) -> String {
        self.next.replace(self.next.get() + 1).to_string()
    }

    fn free_page(&self, id: &str) {
        let _ = lock(&self.page_waiting).remove(id);
    }

    pub(crate) fn module(self: &Rc<Self>) -> HostModule {
        let receiver = self.queue.1.clone();
        let waiting = self.page_waiting.clone();
        let (replies, failures) = (self.clone(), self.clone());
        HostModule::new("kagan/jobs")
            .declarations(
                "export interface Job { id: string; kind: string; [field: string]: unknown }\n\
                 export function next(): Promise<Job>;\n\
                 export function reply(id: string, value: unknown): void;\n\
                 export function fail(id: string, message: string): void;",
            )
            .async_function("next", move |_| {
                let receiver = receiver.clone();
                let waiting = waiting.clone();
                Ok(async move {
                    loop {
                        let queued = receiver
                            .recv()
                            .await
                            .map_err(|_| HostError::new(UNLOADED))?;
                        match queued {
                            Queued::Job(job) => return Ok(to_host(Value::Object(job))),
                            Queued::Page(id) => {
                                let Some(mut ticket) = lock(&waiting).remove(&id) else {
                                    continue;
                                };
                                if ticket.alive.upgrade().is_some() {
                                    let job = std::mem::take(&mut ticket.job);
                                    drop(ticket);
                                    return Ok(to_host(Value::Object(job)));
                                }
                            }
                        }
                    }
                })
            })
            .function("reply", move |arguments| {
                replies.settle(
                    arguments.string(0)?,
                    Ok(from_host(arguments.value(1).unwrap_or(&HostValue::Null))),
                )
            })
            .function("fail", move |arguments| {
                failures.settle(arguments.string(0)?, Err(arguments.string(1)?.to_owned()))
            })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::Value;

    use super::{Job, Jobs, PAGE_PENDING_CAP};

    #[test]
    fn settling_a_page_before_next_releases_its_bounds() {
        let jobs = Jobs::new();
        let life = Arc::new(());
        for index in 0..=PAGE_PENDING_CAP {
            let message = Value::from(index);
            let job = Job::Page {
                panel_id: "board",
                message: &message,
            };
            let (id, _reply) = jobs
                .send_page(&job, Arc::downgrade(&life), 64)
                .expect("page job");
            assert_eq!(jobs.pending_page_bytes(), 64);
            let outcome = if index % 2 == 0 {
                jobs.settle(&id, Ok(Value::Null))
            } else {
                jobs.settle(&id, Err("no".into()))
            };
            outcome.expect("settle");
            assert_eq!(jobs.pending_page_bytes(), 0);
        }
    }
}
