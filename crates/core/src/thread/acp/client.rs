use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::channel::mpsc;
use kg_terminal::Exit;

use crate::runtime::Runtime;

use super::adapter;
use super::event::{AcpError, AcpEvent};
use super::link::AcpCommand;
use super::proto::{self};
use super::start::Launch;
use super::transport::{
    Progress, Transport, carry, exit_status, join, pump, send, spawn, tail_text,
};
use crate::thread::program::AdapterRun;

mod open;
mod serve;

use open::Wiring;

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;

pub(super) async fn run(
    launch: Launch,
    runtime: Runtime,
    events: async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
) {
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let progress = Progress::new();
    let started = spawn(&launch).and_then(|mut process| {
        let transport = carry(&mut process, &tail, &progress)?;
        Ok((process, transport))
    });
    let (mut process, transport) = match started {
        Ok(started) => started,
        Err(error) => {
            ended(&events, launch.adapter.as_ref(), error).await;
            return;
        }
    };
    let Transport {
        lines,
        frames,
        inbound,
        outbound,
    } = transport;
    let connection = connect(
        inbound,
        outbound,
        Wiring {
            folder: launch.cwd.clone(),
            session: launch.session,
            adapter: launch.adapter,
            events: &events,
            commands,
            runtime: &runtime,
            progress,
            cli: launch.cli,
        },
    );
    let failure = pump(lines, frames, connection, &runtime)
        .await
        .err()
        .map(|error| error.to_string());
    let exit = exit_status(&mut process, &runtime).await;
    // A clean exit needs no explanation; anything else gets the agent's own last words.
    let tail = tail_text(&tail).filter(|_| exit != Some(Exit::Code(0)));
    send(
        &events,
        AcpEvent::Ended {
            exit,
            error: join(failure, tail),
        },
    )
    .await;
}

async fn ended(
    events: &async_channel::Sender<AcpEvent>,
    adapter: Option<&AdapterRun>,
    error: impl ToString,
) {
    if let Some(adapter) = adapter {
        adapter::failed(adapter);
    }
    send(
        events,
        AcpEvent::Ended {
            exit: None,
            error: Some(error.to_string()),
        },
    )
    .await;
}

async fn connect(
    inbound: mpsc::UnboundedReceiver<proto::Message>,
    outbound: mpsc::UnboundedSender<proto::Message>,
    wiring: Wiring<'_>,
) -> Result<(), AcpError> {
    let (connection, session_events, driver) = proto::link(inbound, outbound);
    let talk = open::talk(connection, session_events, wiring);
    match futures::future::select(Box::pin(talk), Box::pin(driver)).await {
        futures::future::Either::Left((result, _)) => result,
        futures::future::Either::Right(((), talk)) => talk.await,
    }
}
