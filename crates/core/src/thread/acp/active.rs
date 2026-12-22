use futures::StreamExt as _;
use futures::channel::mpsc;

use super::proto::{Connection, RpcError, SessionEvent};
use super::wire::ContentBlock;

pub(super) struct Active<'a> {
    id: String,
    connection: &'a Connection,
    pub(super) events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
}

impl<'a> Active<'a> {
    pub(super) fn new(
        id: String,
        connection: &'a Connection,
        events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    ) -> Self {
        Self {
            id,
            connection,
            events,
        }
    }

    pub(super) fn session_id(&self) -> &str {
        &self.id
    }

    pub(super) fn connection(&self) -> &Connection {
        self.connection
    }

    pub(super) fn send_prompt_blocks(&self, prompt: Vec<ContentBlock>) -> Result<(), RpcError> {
        self.connection.prompt(&self.id, prompt)
    }

    pub(super) async fn read_update(&mut self) -> Option<SessionEvent> {
        self.events.next().await
    }
}
