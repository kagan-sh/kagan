use async_channel::Sender;
use kg_domain::OpError;
use kg_store::Store;
use tokio::sync::oneshot;

use crate::runtime::{Runtime, RuntimeTask};

pub(crate) type Result<T> = std::result::Result<T, OpError>;
type Job = Box<dyn FnOnce(&mut Store) + Send>;

#[derive(Clone)]
pub(crate) struct Database {
    send: Sender<Job>,
}

impl Database {
    pub(crate) fn new(mut store: Store, runtime: &Runtime) -> (Self, RuntimeTask<()>) {
        let (send, receive) = async_channel::unbounded::<Job>();
        let task = match runtime {
            Runtime::Tokio(_) => runtime.spawn_blocking(move || {
                while let Ok(job) = receive.recv_blocking() {
                    job(&mut store);
                }
            }),
            Runtime::Gpui(_) => runtime.spawn(async move {
                while let Ok(job) = receive.recv().await {
                    job(&mut store);
                }
            }),
        };
        (Self { send }, task)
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
            .ok_or_else(|| crate::workspace::missing("project", id))
    }

    pub(crate) async fn conversation(
        &self,
        id: &kg_domain::ThreadId,
    ) -> Result<Option<kg_domain::Conversation>> {
        let lookup = id.clone();
        self.call(move |store| store.conversation(&lookup)).await
    }
}
