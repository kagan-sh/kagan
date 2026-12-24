use async_channel::Sender;
use kg_domain::OpError;
use kg_store::Store;
use tokio::sync::oneshot;

use crate::common::missing;
use crate::runtime::{Runtime, RuntimeTask};

pub(crate) type Result<T> = std::result::Result<T, OpError>;
type Job = Box<dyn FnOnce(&mut Store) + Send>;

#[derive(Clone)]
pub(crate) struct Database {
    send: Sender<Job>,
}

pub(crate) struct DatabaseTask {
    send: Sender<Job>,
    _task: RuntimeTask<()>,
}

impl Drop for DatabaseTask {
    fn drop(&mut self) {
        self.send.close();
    }
}

impl Database {
    pub(crate) fn new(mut store: Store, runtime: &Runtime) -> (Self, DatabaseTask) {
        let (send, receive) = async_channel::unbounded::<Job>();
        let task = match runtime {
            Runtime::Tokio(_) => runtime.spawn_blocking(move || {
                while let Ok(job) = receive.recv_blocking() {
                    job(&mut store);
                }
            }),
            #[cfg(any(test, feature = "test"))]
            Runtime::Custom(_) => runtime.spawn(async move {
                while let Ok(job) = receive.recv().await {
                    job(&mut store);
                }
            }),
        };
        (
            Self { send: send.clone() },
            DatabaseTask { send, _task: task },
        )
    }

    pub(crate) async fn call<T: Send + 'static>(
        &self,
        call: impl FnOnce(&mut Store) -> kg_store::Result<T> + Send + 'static,
    ) -> Result<T> {
        let (send, receive) = oneshot::channel();
        self.send
            .send(Box::new(move |store| {
                let result = call(store).map_err(|error| match error {
                    kg_store::Error::NotFound { what, id } => {
                        OpError::NotFound(format!("{what} {id} not found"))
                    }
                    kg_store::Error::Sqlite(error) => OpError::Failed(error.to_string()),
                    kg_store::Error::Conflict(message) => OpError::Invalid(message),
                    error @ (kg_store::Error::Future { .. }
                    | kg_store::Error::Foreign { .. }
                    | kg_store::Error::Io(_)) => OpError::Failed(error.to_string()),
                });
                // The caller dropped its receiver, so nobody wants the result.
                let _ = send.send(result);
            }))
            .await
            .map_err(|_| OpError::Failed("database closed".into()))?;
        receive
            .await
            .map_err(|_| OpError::Failed("database closed".into()))?
    }

    pub(crate) async fn project(&self, id: &kg_domain::ProjectId) -> Result<kg_domain::Project> {
        let lookup = id.clone();
        self.call(move |store| store.project(&lookup))
            .await?
            .ok_or_else(|| missing("project", id))
    }

    pub(crate) async fn thread(&self, id: &kg_domain::ThreadId) -> Result<kg_domain::Thread> {
        let lookup = id.clone();
        self.call(move |store| store.thread(&lookup))
            .await?
            .ok_or_else(|| missing("thread", id))
    }

    pub(crate) async fn environment(
        &self,
        id: &kg_domain::EnvironmentId,
    ) -> Result<kg_domain::Environment> {
        let lookup = id.clone();
        self.call(move |store| store.environment(&lookup))
            .await?
            .ok_or_else(|| missing("environment", id))
    }

    pub(crate) async fn put_environment(
        &self,
        environment: kg_domain::Environment,
    ) -> Result<kg_domain::Environment> {
        self.call(move |store| {
            store.put_environment(&environment)?;
            Ok(environment)
        })
        .await
    }

    pub(crate) async fn ready_environment(
        &self,
        id: &kg_domain::ThreadId,
    ) -> Result<kg_domain::Environment> {
        let environment_id = self
            .thread(id)
            .await?
            .environment_id
            .ok_or_else(|| OpError::Invalid("thread has no environment".into()))?;
        let environment = self.environment(&environment_id).await?;
        if environment.status != kg_domain::EnvironmentStatus::Ready {
            return Err(OpError::Failed("environment is not ready".into()));
        }
        Ok(environment)
    }

    pub(crate) async fn conversation(
        &self,
        id: &kg_domain::ThreadId,
    ) -> Result<Option<kg_domain::Conversation>> {
        let lookup = id.clone();
        self.call(move |store| store.conversation(&lookup)).await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Database;
    use crate::runtime::Runtime;

    #[test]
    fn tokio_database_worker_exits_when_owner_drops_while_clone_lives() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .enable_time()
            .build()
            .expect("tokio runtime builds");
        let runtime = Runtime::tokio(rt.handle().clone());
        let dir = tempfile::tempdir().expect("temp dir creates");
        let store = kg_store::Store::open(dir.path().join("kagan.db")).expect("store opens");
        let (db, task) = Database::new(store, &runtime);
        let clone = db.clone();

        rt.block_on(async {
            let projects = clone
                .call(|store| store.projects())
                .await
                .expect("query runs");
            assert!(projects.is_empty());
        });
        drop(task);

        rt.block_on(async {
            let closed =
                tokio::time::timeout(Duration::from_secs(1), clone.call(|store| store.projects()))
                    .await;
            assert!(matches!(closed, Ok(Err(_))));

            let worker_freed =
                tokio::time::timeout(Duration::from_secs(1), runtime.spawn_blocking(|| 42u32))
                    .await;
            assert!(matches!(worker_freed, Ok(42)));
        });
    }
}
